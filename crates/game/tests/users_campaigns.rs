//! Starts every campaign scenario in the user's data (`game/campaigns`, `game/data/db`, both
//! git-ignored), if present: its map, and every unit its players own, placed at its tile's
//! center with its saved health and its scenario id, the players' stockpiles, epochs and
//! diplomacy, and its triggers. Every unit on the map must spawn, the world and its triggers
//! must run for ten seconds of game time, and two worlds built from the same file must agree on
//! their checksums all the way.

use game::classes::{CLASS_COUNT_MAX, Class};
use game::combat::Tables;
use game::digest::Digest;
use game::triggers::{self, EventKind, Triggers};
use game::units::{UNIT_COUNT_MAX, UNITS_AT_FIRST, Unit};
use game::world::{PLAYER_COUNT_MAX, Rules, World};
use rts_engine::map::{Map, Storage, Tile, counts};
use std::{fs, path::PathBuf};

mod common;

/// Ten seconds of game time: twenty trigger passes.
const TICKS: u32 = 200;

/// Defines one test per part, each calling `$check(part)`, so a test runner that runs tests side
/// by side (`cargo nextest run`) can run the parts together.
macro_rules! in_parts {
    ($check:ident: $($name:ident $part:literal)*) => {
        $(
            #[test]
            fn $name() {
                const _: () = assert!($part < PARTS);
                $check($part);
            }
        )*
    };
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game")
}

struct Data {
    techs: Vec<game::techs::Tech>,
    classes: Vec<Class>,
    tables: Tables,
    terrain_classes: Vec<u8>,
    /// One unit AI table per behavior group, and the stances (leaked: they live for the test).
    scripts: &'static [tai::Table<'static>],
    stances: Vec<game::behavior::Stance>,
    /// The computer players' attributes (`dbcpbehavior`) and the classes they build with,
    /// found by `dbobjects` name.
    attributes: Box<[game::computer::Attribute; game::computer::ATTRIBUTE_COUNT]>,
    roster: game::computer::Roster,
    /// Every graphic's turrets, from the models (`common::turrets`).
    turrets: Box<game::turrets::Table>,
    /// The calamity classes by `dbcalamity` position, at the default variant's damage factor,
    /// which a saved game's cast goals name (`game::restore_goals`).
    calamities: Vec<game::calamity::Class>,
    /// The unit sets (`dbunitset`), which say what a wall or a gate is: with none, a wall joins
    /// its owner's repair sites from a save and nothing takes it off as it is finished.
    sets: Vec<[u64; game::effects::SET_WORDS]>,
}

/// The position of the `dbobjects` record named `name`.
fn class_named(objects: &[u8], name: &str) -> Option<u16> {
    use db::generated::dbobjects::{RECORD_BYTES, Row};
    let table = db::Table::parse(objects, RECORD_BYTES).ok()?;
    (0..table.count())
        .find(|p| Row::new(table.record(*p).unwrap()).unwrap().name() == name.as_bytes())
        .and_then(|p| u16::try_from(p).ok())
}

/// Loads `<group>.tai` for every behavior group, with includes found without regard to case;
/// a group with no script (an empty name) gets a table holding only Idle.
fn scripts(
    names: &[[u8; game::classes::BEHAVIOR_NAME_BYTES]],
) -> Option<&'static [tai::Table<'static>]> {
    let folder = root().join("data/unit ai scripts");
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for entry in fs::read_dir(folder).ok()?.flatten() {
        let path = entry.path();
        let stem = path.file_stem()?.to_string_lossy().to_lowercase();
        files.push((stem, fs::read(&path).ok()?));
    }
    let files: &'static [(String, Vec<u8>)] = Box::leak(files.into_boxed_slice());
    let mut tables = Vec::new();
    for name in names {
        let name = String::from_utf8_lossy(
            &name[..name.iter().position(|b| *b == 0).unwrap_or(name.len())],
        )
        .to_lowercase();
        let root_script: &'static [u8] =
            files.iter().find(|(n, _)| *n == name).map_or(&[], |(_, b)| b.as_slice());
        let storage = tai::Storage {
            actions: Box::leak(vec![tai::Action::default(); 256].into_boxed_slice()),
            transitions: Box::leak(vec![tai::Transition::default(); 1024].into_boxed_slice()),
            conditions: Box::leak(vec![0u16; 4096].into_boxed_slice()),
        };
        let mut include = |wanted: &[u8]| {
            let wanted = String::from_utf8_lossy(wanted).to_lowercase();
            files.iter().find(|(n, _)| *n == wanted).map(|(_, b)| b.as_slice())
        };
        tables.push(tai::load(root_script, &mut include, storage).ok()?);
    }
    Some(Box::leak(tables.into_boxed_slice()))
}

fn data() -> Option<Data> {
    let db = root().join("data/db");
    let read = |name: &str| fs::read(db.join(name)).ok();
    let mut classes = vec![Class::default(); CLASS_COUNT_MAX];
    game::classes::load(&read("dbobjects.dat")?, &mut classes).ok()?;
    let mut names = vec![[0u8; game::classes::BEHAVIOR_NAME_BYTES]; 128];
    let groups =
        game::classes::behavior_groups(&read("dbobjects.dat")?, &mut classes, &mut names).ok()?;
    let scripts = scripts(&names[..groups as usize])?;
    let mut stances = vec![game::behavior::Stance::default(); 16];
    let stance_count =
        game::behavior::load_stances(&read("dbunitbehavior.dat")?, &mut stances).ok()?;
    stances.truncate(stance_count as usize);
    let tables =
        Tables::load(&read("dbweapontohit.dat")?, &read("dbfamily.dat")?, &read("dbworld.dat")?)
            .ok()?;
    let mut terrain_classes = Vec::new();
    db::variable::frame("dbterrain.dat", &read("dbterrain.dat")?, &mut |piece| {
        if piece.kind == "terrain" {
            let row = db::generated::dbterrain_terrain::Row::new(piece.record).expect("a block");
            terrain_classes.push(if row.slot() == -1 {
                0
            } else {
                u8::try_from(row.tile_class()).unwrap()
            });
        }
    })
    .ok()?;
    let mut techs = vec![game::techs::Tech::default(); game::techs::TECH_COUNT_MAX];
    let count = game::techs::load(&read("dbtechtree.dat")?, &mut techs).ok()?;
    techs.truncate(count as usize);
    let objects = read("dbobjects.dat")?;
    let named = |name: &str| class_named(&objects, name);
    let roster = game::computer::Roster {
        citizen: named("Citizen")?,
        town_center: named("b  Town Center")?,
        house: named("b  House"),
        barracks: named("b  Barracks"),
        soldiers: [
            named("Inf06 - LongSword"),
            named("Inf04 - Short Sword"),
            named("Inf02 - Spearman"),
            named("Inf01 - Clubman"),
        ],
    };
    let mut attributes =
        Box::new([game::computer::Attribute::default(); game::computer::ATTRIBUTE_COUNT]);
    game::computer::load_attributes(&read("dbcpbehavior.dat")?, &mut attributes).ok()?;
    let turrets = common::turrets(&root(), &classes)?;
    let mut calamities =
        vec![game::calamity::Class::default(); game::calamity::CALAMITY_CLASSES_MAX];
    let files = (&read("dbcalamity.dat")?[..], &read("dbgfxeffects.dat")?[..]);
    game::calamity::load_classes(files, 1.0, &mut calamities).ok()?;
    let empty = [0u64; game::effects::SET_WORDS];
    let mut sets = vec![empty; game::effects::UNIT_SET_COUNT_MAX];
    let mut scratch = sets.clone();
    let file = read("dbunitset.dat")?;
    let count = game::effects::load_sets(&file, &classes, &mut sets, &mut scratch).ok()?;
    sets.truncate(count as usize);
    Some(Data {
        sets,
        calamities,
        techs,
        classes,
        tables,
        terrain_classes,
        scripts,
        stances,
        attributes,
        roster,
        turrets,
    })
}

/// A scenario's unpacked map, players and scenario chunks, and the scenario chunk's version.
struct Chunks {
    map: Vec<u8>,
    players: Vec<u8>,
    scenario: Vec<u8>,
    version: (u32, u32),
}

fn chunks(path: &PathBuf) -> Chunks {
    let bytes = fs::read(path).unwrap();
    let scenario = scenario::Scenario::parse(&bytes).unwrap();
    let unpack = |kind| {
        let chunk = scenario.chunks().flatten().find(|c| c.kind == kind).unwrap();
        let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
        chunk.read_into(&mut body).unwrap();
        (body, (chunk.major, chunk.minor))
    };
    let (map, _) = unpack(scenario::ChunkKind::Map);
    let (players, _) = unpack(scenario::ChunkKind::Players);
    let (scenario, version) = unpack(scenario::ChunkKind::Scenario);
    Chunks { map, players, scenario, version }
}

/// What one run of a scenario did.
#[derive(Debug, Default, PartialEq, Eq)]
struct Run {
    spawned: u32,
    off_map: u32,
    checksum: u64,
    /// The world's and its triggers' digest, part by part.
    digest: Option<Digest>,
    /// Trigger events by kind: shown, won, lost, unsupported.
    events: [u32; 4],
    fired: u32,
    report: triggers::Report,
    /// Land and water areas the map analysis labelled (`game::continents`).
    areas: u16,
}

/// Every array the triggers borrow, sized from the chunk with room to grow.
struct TriggerStorage {
    triggers: Vec<triggers::Trigger>,
    condition_references: Vec<triggers::ConditionReference>,
    effect_references: Vec<triggers::EffectReference>,
    conditions: Vec<triggers::Condition>,
    effects: Vec<triggers::Effect>,
    objects: Vec<triggers::Object>,
    areas: Vec<triggers::Area>,
    members: Vec<u32>,
    pending: Vec<triggers::Pending>,
    scratch: Vec<u32>,
    nearby: Vec<u32>,
    deeper: Vec<u32>,
    tiles: Vec<u32>,
    town_tiles: Vec<u32>,
    names: Vec<triggers::ClassName>,
    extras: Vec<triggers::extra::Extra>,
    dialogs: Vec<triggers::Dialog>,
}

impl TriggerStorage {
    fn new(capacity: triggers::Capacity) -> TriggerStorage {
        let n = |count: u32| count as usize;
        TriggerStorage {
            triggers: vec![Default::default(); n(capacity.triggers)],
            condition_references: vec![Default::default(); n(capacity.condition_references)],
            effect_references: vec![Default::default(); n(capacity.effect_references)],
            conditions: vec![Default::default(); n(capacity.conditions)],
            effects: vec![Default::default(); n(capacity.effects)],
            objects: vec![Default::default(); n(capacity.objects)],
            areas: vec![Default::default(); n(capacity.areas)],
            members: vec![0; n(capacity.members) + (1 << 16)],
            pending: vec![Default::default(); 1 << 12],
            scratch: vec![0; UNIT_COUNT_MAX as usize],
            nearby: vec![0; UNIT_COUNT_MAX as usize],
            deeper: vec![0; UNIT_COUNT_MAX as usize],
            tiles: vec![0; triggers::TILES_MAX],
            town_tiles: vec![0; triggers::TOWN_TILES_MAX],
            names: vec![Default::default(); triggers::CLASS_NAMES_MAX],
            extras: vec![Default::default(); triggers::extra::EXTRAS_MAX],
            dialogs: vec![Default::default(); triggers::DIALOG_COUNT_MAX],
        }
    }

    fn storage(&mut self) -> triggers::Storage<'_> {
        triggers::Storage {
            triggers: &mut self.triggers,
            condition_references: &mut self.condition_references,
            effect_references: &mut self.effect_references,
            conditions: &mut self.conditions,
            effects: &mut self.effects,
            objects: &mut self.objects,
            areas: &mut self.areas,
            members: &mut self.members,
            pending: &mut self.pending,
            scratch: &mut self.scratch,
            nearby: &mut self.nearby,
            deeper: &mut self.deeper,
            tiles: &mut self.tiles,
            town_tiles: &mut self.town_tiles,
            names: &mut self.names,
            extras: &mut self.extras,
            dialogs: &mut self.dialogs,
        }
    }
}

/// Places the scenario's players and units in the world; returns (units spawned, units off
/// the map).
fn populate(world: &mut World<'_>, data: &Data, players_chunk: &[u8]) -> (u32, u32) {
    let (mut spawned, mut off_map) = (0u32, 0u32);
    let mut players = Vec::new();
    let mut found = |player: scenario::players::Player<'_>| {
        players.push((player.index, player.stockpile, player.diplomacy, player.epoch));
    };
    scenario::players::read(players_chunk, &mut found, &mut |unit| {
        let class = u16::try_from(unit.class_id).unwrap();
        let full = data.classes[usize::from(class)].hit_points as f32;
        let health =
            u32::try_from(rts_engine::scalar::round_ties_even(unit.hit_points * full).max(1))
                .unwrap();
        let owner = u8::try_from(unit.owner).unwrap();
        // Units off the map (garrisoned, carried, in airports) are held: they exist for the
        // triggers but stand nowhere.
        let placed = if unit.tile_x == scenario::players::OFF_MAP {
            off_map += 1;
            world.spawn_held(owner, class, Some(health), unit.unit_id)
        } else {
            spawned += 1;
            let at = (unit.tile_x as f32 + 0.5, unit.tile_y as f32 + 0.5);
            world.spawn_with_id(owner, class, at, Some(health), unit.unit_id)
        };
        placed.unwrap_or_else(|e| panic!("{unit:?}: {e:?}"));
    })
    .unwrap();
    for (index, stockpile, diplomacy, epoch) in players {
        let player = u8::try_from(index).unwrap();
        // Diplomacy: stance 1 is war, 0 is self or an ally.
        for (other, stance) in (0u8..).zip(diplomacy) {
            world.set_war(player, other, stance == 1);
        }
        assert_eq!(stockpile[..2], [0, 0], "slots 0 and 1 hold no resource");
        world.set_stockpile(player, stockpile);
        if let Some(epoch) =
            epoch.and_then(|e| u8::try_from(e).ok()).filter(|e| *e < game::techs::EPOCH_COUNT)
        {
            world.set_epoch(player, epoch);
        }
    }
    (spawned, off_map)
}

/// Builds the scenario's world and triggers, runs them, and says what happened.
/// A path search's buffers for a map of `grid` tiles.
struct PathBuffers {
    grids: [Vec<u32>; 3],
    state: Vec<u8>,
    heap: Vec<(u32, u32, u32)>,
    parked: Vec<rts_engine::path::Parked>,
}

impl PathBuffers {
    fn new(grid: usize) -> PathBuffers {
        let grids = [vec![0; grid], vec![0; grid], vec![0; grid]];
        let parked = vec![rts_engine::path::Parked::default(); 1 << 16];
        PathBuffers { grids, state: vec![0; grid], heap: vec![(0, 0, 0); 1 << 16], parked }
    }

    fn storage(&mut self) -> rts_engine::path::Storage<'_> {
        let [stamp, cost, parent] = &mut self.grids;
        let (state, heap, parked) = (&mut self.state, &mut self.heap, &mut self.parked);
        rts_engine::path::Storage { stamp, cost, parent, state, heap, parked }
    }
}

fn start(data: &Data, chunks: &Chunks) -> Run {
    let source = scenario::map::Map::parse(&chunks.map).unwrap();
    let side = source.side_a + source.side_b;
    let players = u32::try_from(PLAYER_COUNT_MAX).unwrap();
    let (tiles, vertices, visibility) = counts(side, players);
    let (mut tile_storage, mut heights, mut counters) = (
        vec![Tile::default(); tiles as usize],
        vec![0.0; vertices as usize],
        vec![0; visibility as usize],
    );
    let storage =
        Storage { tiles: &mut tile_storage, heights: &mut heights, visibility: &mut counters };
    let map = Map::load(&source, &data.terrain_classes, players, storage).unwrap();
    let grid = (side * side) as usize;
    let mut buffers = PathBuffers::new(grid);
    let path = buffers.storage();
    let mut unit_tables = UnitTables::new();
    let rules = Rules {
        classes: &data.classes,
        combat: &data.tables,
        techs: &data.techs,
        catalog: game::effects::Catalog::empty(),
    };
    let mut stats = vec![Class::default(); PLAYER_COUNT_MAX * data.classes.len()];
    let tables = unit_tables.storage();
    let mut world =
        World::new(1, u8::try_from(players).unwrap(), map, rules, tables, &mut stats, path);
    let areas = world.continents().count();
    world.set_behaviors(game::behavior::Behaviors { tables: data.scripts, stances: &data.stances });
    world.set_turrets(&data.turrets);
    let (spawned, off_map) = populate(&mut world, data, &chunks.players);
    let (major, minor) = chunks.version;
    let capacity = triggers::capacity(&chunks.scenario, major, minor).unwrap();
    let mut trigger_storage = TriggerStorage::new(capacity);
    // The campaigns are played by one person, as player 1.
    let setup = triggers::Setup { humans: 1 << 1, difficulty: 1 };
    // Every player but the human (player 1) and the world is a computer player.
    let mask = ((1u32 << world.player_count()) - 1) & !0b11;
    let difficulty = game::computer::Difficulty::Medium;
    let mut computers =
        game::computer::Computers::new(&world, mask, &data.attributes, data.roster, difficulty);
    let mut triggers =
        Triggers::load(&chunks.scenario, major, minor, setup, trigger_storage.storage()).unwrap();
    let mut events = [0u32; 4];
    for _ in 0..TICKS {
        // The computer player, then the triggers, inside the tick before its victory check.
        world.step_with(&mut |w| {
            computers.step(w);
            triggers.step(w, &mut |event| {
                let kind = match event.kind {
                    EventKind::Shown => 0,
                    EventKind::Won => 1,
                    EventKind::Lost => 2,
                    EventKind::Unsupported => 3,
                };
                events[kind] += 1;
            });
        });
    }
    let fired = (0..capacity.triggers).filter(|t| triggers.trigger(*t).unwrap().fired).count();
    Run {
        spawned,
        off_map,
        checksum: computers.hash(triggers.hash(world.checksum())),
        digest: Some(Digest::of(&world).with_triggers(&triggers)),
        events,
        fired: u32::try_from(fired).unwrap(),
        report: triggers.report(),
        areas,
    }
}

#[test]
fn every_campaign_starts_and_plays() {
    let mut paths: Vec<PathBuf> = fs::read_dir(root().join("campaigns"))
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|c| fs::read_dir(c.path().join("scenarios")).into_iter().flatten().flatten())
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "scn"))
        .collect();
    paths.sort();
    let Some(data) = data().filter(|_| !paths.is_empty()) else {
        eprintln!("no game/campaigns or game/data; skipping");
        return;
    };
    let (mut spawned, mut off_map, mut fired) = (0u32, 0u32, 0u32);
    let mut events = [0u32; 4];
    let mut unsupported = [0u32; 4];
    for path in &paths {
        let chunks = chunks(path);
        let run = start(&data, &chunks);
        assert_eq!(run, start(&data, &chunks), "{}", path.display());
        assert_eq!(
            (run.report.members_full, run.report.pending_full),
            (0, 0),
            "{}",
            path.display()
        );
        eprintln!(
            "{}: {} areas, {} triggers fired, events {:?}",
            path.file_name().unwrap().display(),
            run.areas,
            run.fired,
            run.events
        );
        spawned += run.spawned;
        off_map += run.off_map;
        fired += run.fired;
        events.iter_mut().zip(run.events).for_each(|(total, n)| *total += n);
        unsupported[0] += run.report.conditions_unsupported;
        unsupported[1] += run.report.effects_unsupported;
        unsupported[2] += run.report.objects_unsupported;
        unsupported[3] += run.report.triggers_dormant;
    }
    eprintln!(
        "{} campaigns: {spawned} units on their maps, {off_map} held off the map; {fired} \
         triggers fired in the first ten seconds, events (shown, won, lost, unsupported) {events:?}; \
         unsupported conditions, effects, objects, dormant triggers {unsupported:?}",
        paths.len()
    );
    assert_eq!(spawned + off_map, 115_694, "every present unit is accounted for");
    assert!(fired > 0, "campaigns open with triggers");
}

/// Each campaign scenario rewritten as a saved game ninety seconds in (its physics chunk's
/// clock set, every chunk stored), then loaded the way the original's saved games load
/// (`game::original`): the clock becomes tick 1800, the generator takes the file's state, every
/// unit is placed or held with none refused, every saved goal becomes an order or is counted as
/// dropped, and two loads of the same file give the same original checksum at load and run on
/// in step.
#[test]
fn every_campaign_resumes_as_a_saved_game() {
    let paths = campaign_paths();
    let Some(data) = data().filter(|_| !paths.is_empty()) else {
        eprintln!("no game/campaigns or game/data; skipping");
        return;
    };
    let (mut units, mut granted, mut resumed, mut dropped) = (0u32, 0u32, 0u32, 0u32);
    let mut stranded = 0u32;
    for path in &paths {
        let saved = as_saved_game(&fs::read(path).unwrap(), 90_000.0);
        let resumption = resume(&data, &saved);
        let loaded = resumption.loaded;
        // 90 s in the file's own steps: 1800 at speed 1.0, 1200 at the Learning Campaign's 1.5.
        let (world_chunk, world_version) =
            unpacked(&fs::read(path).unwrap(), scenario::ChunkKind::World);
        let speed = scenario::world::read(&world_chunk, world_version).unwrap().game_speed;
        let step = rts_engine::time::Step::STANDARD.with_speed(speed).milliseconds;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "whole ticks")]
        let ticks = (90_000.0 / step) as u32;
        assert_eq!(loaded.tick, ticks, "{}", path.display());
        assert_eq!(loaded.refused, 0, "{}", path.display());
        assert!(loaded.random_resumed, "{}: saved in play", path.display());
        assert_eq!(resume(&data, &saved), resumption, "{}", path.display());
        units += loaded.placed + loaded.held;
        granted += loaded.granted;
        resumed += loaded.resumed;
        dropped += loaded.dropped;
        stranded += loaded.stranded;
    }
    eprintln!(
        "{} saved games: {units} units, {granted} researched techs granted, {resumed} goals \
         resumed as orders, {dropped} dropped, {stranded} stranded",
        paths.len()
    );
    assert_eq!(units, 115_694, "every present unit is accounted for");
    assert!(granted > 0, "the campaigns' trees hold researched techs");
    assert!(resumed > 0, "the campaigns' units hold goals");
}

/// Every original saved game in the user's data, if any: the install's `Saved Games` folder,
/// any file under `game/saves` that is not the port's own (`EESV`/`EEGM`), and the user's saves
/// from the original in `game/saves/original` (named here by index only: their names are the
/// user's). Each loads with no unit refused, its clock and generator as saved, and two loads
/// give the same original checksum at load and after a second of play.
fn every_saved_game_resumes(part: usize) {
    assert!(part < PARTS, "part {part} of {PARTS}");
    let mut paths = Vec::new();
    let folders = [
        root().join("installed/Empire Earth/Data/Saved Games"),
        root().join("saves"),
        root().join("saves/original"),
    ];
    for folder in folders {
        let found = fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
        paths.extend(found.filter(|path| path.is_file()));
    }
    paths.retain(|path| fs::read(path).is_ok_and(|bytes| original_saved_game(&bytes)));
    paths.sort();
    let Some(data) = data().filter(|_| !paths.is_empty()) else {
        eprintln!("no original saved games under game/; skipping");
        return;
    };
    let mut totals = game::original::Loaded::default();
    for (index, path) in paths.iter().enumerate().skip(part).step_by(PARTS) {
        let file = fs::read(path).unwrap();
        let resumption = resume(&data, &file);
        eprintln!("save {index}: {resumption:?}");
        let loaded = resumption.loaded;
        assert_eq!(loaded.refused, 0, "save {index}");
        assert_eq!(loaded.random_resumed, loaded.tick > 0, "save {index}");
        assert_eq!(resume(&data, &file), resumption, "save {index}: stable");
        // The computer players' groups: every sub-group with units or a request is taken
        // (`computer::groups::load`).
        assert_eq!(loaded.groups[2], 0, "save {index}: {:?}", loaded.groups);
        totals.placed += loaded.placed;
        for (total, count) in totals.groups.iter_mut().zip(loaded.groups) {
            *total += count;
        }
        totals.held += loaded.held;
        totals.resumed += loaded.resumed;
        totals.dropped += loaded.dropped;
        totals.stranded += loaded.stranded;
        totals.carried += loaded.carried;
    }
    eprintln!("{} saves: {totals:?}", paths.len());
    assert!(totals.carried <= totals.held, "only held units go aboard");
}

in_parts! { every_saved_game_resumes:
    every_saved_game_resumes_0 0
    every_saved_game_resumes_1 1
    every_saved_game_resumes_2 2
    every_saved_game_resumes_3 3
    every_saved_game_resumes_4 4
    every_saved_game_resumes_5 5
    every_saved_game_resumes_6 6
    every_saved_game_resumes_7 7
}

/// Whether a file is in the original's scenario container with the chunks a saved game needs,
/// rather than the port's own save.
fn original_saved_game(bytes: &[u8]) -> bool {
    let own = bytes.starts_with(&game::save::GAME_MAGIC) || bytes.starts_with(&game::save::MAGIC);
    let Ok(parsed) = scenario::Scenario::parse(bytes) else { return false };
    let kinds: Vec<scenario::ChunkKind> = parsed.chunks().flatten().map(|c| c.kind).collect();
    let needed = [scenario::ChunkKind::Map, scenario::ChunkKind::Players];
    !own && needed.iter().all(|k| kinds.contains(k)) && kinds.contains(&scenario::ChunkKind::World)
}

fn campaign_paths() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(root().join("campaigns"))
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|c| fs::read_dir(c.path().join("scenarios")).into_iter().flatten().flatten())
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "scn"))
        .collect();
    paths.sort();
    paths
}

/// How many tests the long per-campaign checks are cut into, so a test runner that runs tests
/// side by side (`cargo nextest run`) can run the parts together. Part `k` takes every
/// [`PARTS`]th campaign from the `k`th, so the parts hold the same campaigns as one test over
/// all of them would, in the same sorted order.
const PARTS: usize = 8;

/// The campaigns of part `part` of [`PARTS`].
fn campaign_part(part: usize) -> Vec<PathBuf> {
    assert!(part < PARTS, "part {part} of {PARTS}");
    let all = campaign_paths();
    let taken: Vec<PathBuf> = all.iter().skip(part).step_by(PARTS).cloned().collect();
    assert!(taken.len() <= all.len().div_ceil(PARTS), "a part holds its share");
    taken
}

/// The chunk of `kind` in a file, unpacked, with its version.
fn unpacked(file: &[u8], kind: scenario::ChunkKind) -> (Vec<u8>, (u32, u32)) {
    let parsed = scenario::Scenario::parse(file).unwrap();
    let chunk = parsed.chunks().map(Result::unwrap).find(|c| c.kind == kind).unwrap();
    let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
    chunk.read_into(&mut body).unwrap();
    (body, (chunk.major, chunk.minor))
}

/// The scenario as a saved game made `milliseconds` into play would keep its clock.
fn as_saved_game(file: &[u8], milliseconds: f32) -> Vec<u8> {
    let parsed = scenario::Scenario::parse(file).unwrap();
    let mut bodies = Vec::new();
    for chunk in parsed.chunks().map(Result::unwrap) {
        let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
        chunk.read_into(&mut body).unwrap();
        if chunk.kind == scenario::ChunkKind::Other(8) {
            let version = (chunk.major, chunk.minor);
            scenario::physics::set_game_milliseconds(&mut body, version, milliseconds).unwrap();
        }
        bodies.push((chunk, body));
    }
    let chunks: Vec<scenario::Chunk<'_>> =
        bodies.iter().map(|(c, b)| scenario::Chunk { body: b, ..*c }).collect();
    let needed =
        4 + parsed.header_bytes.len() + bodies.iter().map(|(_, b)| 16 + b.len()).sum::<usize>();
    let mut output = vec![0u8; needed];
    let length = scenario::write(parsed.header_bytes, &chunks, &mut output).unwrap();
    output.truncate(length as usize);
    output
}

/// What [`resume`] saw: the load, the original's checksum right after it (no messages
/// executed) and after a second of play, and the port's checksum then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Resumption {
    loaded: game::original::Loaded,
    original_at_load: u32,
    original_after: u32,
    checksum: u64,
    /// The towns' patrol points made, out of `game::start::TOWN_POINTS_MAX`.
    town_points: usize,
}

/// Loads a saved game into a fresh world on its map, runs it for a second, and gives what the
/// load did and the checksums.
fn resume(data: &Data, file: &[u8]) -> Resumption {
    with_world_loaded(data, file, (true, false), &mut |world, loaded| {
        let counters = game::parity::OriginalCounters::default();
        let original_at_load = world.original_checksum(counters);
        for _ in 0..rts_engine::time::TICKS_PER_SECOND {
            world.step();
        }
        let original_after = world.original_checksum(counters);
        let (checksum, town_points) = (world.checksum(), world.town_points().len());
        assert!(town_points < game::start::TOWN_POINTS_MAX, "room for every point");
        Resumption { loaded, original_at_load, original_after, checksum, town_points }
    })
}

/// Loads a saved game into a fresh world on its map and hands the world, with what the load
/// did, to `then`. A game saved in play stays as its file has it, without the set-up's orders
/// (`World::keep_as_saved`), so that it can be compared with the file.
fn with_world<T>(
    data: &Data,
    file: &[u8],
    then: &mut dyn FnMut(&mut World<'_>, game::original::Loaded) -> T,
) -> T {
    with_world_loaded(data, file, (true, in_play(file)), then)
}

/// Whether a file was saved in play: past time 0.
fn in_play(file: &[u8]) -> bool {
    let (chunk, version) = unpacked(file, scenario::ChunkKind::Other(8));
    scenario::physics::read(&chunk, version).unwrap().game_milliseconds > 0.0
}

/// [`with_world`], with the computer players' units on cliffs stranded at the load as the
/// original strands them (`strand`), or kept, for a check against the file as it was written;
/// and a game saved in play left as saved (`as_saved`), or set up as the original does one.
fn with_world_loaded<T>(
    data: &Data,
    file: &[u8],
    (strand, as_saved): (bool, bool),
    then: &mut dyn FnMut(&mut World<'_>, game::original::Loaded) -> T,
) -> T {
    with_world_traced(data, file, (strand, as_saved, false), then)
}

/// [`with_world_loaded`], with the generator's draws recorded from before the load (`traced`).
fn with_world_traced<T>(
    data: &Data,
    file: &[u8],
    (strand, as_saved, traced): (bool, bool, bool),
    then: &mut dyn FnMut(&mut World<'_>, game::original::Loaded) -> T,
) -> T {
    let (map_chunk, _) = unpacked(file, scenario::ChunkKind::Map);
    let (players_chunk, _) = unpacked(file, scenario::ChunkKind::Players);
    let (world_chunk, world_version) = unpacked(file, scenario::ChunkKind::World);
    let (physics_chunk, physics_version) = unpacked(file, scenario::ChunkKind::Other(8));
    let settings = scenario::world::read(&world_chunk, world_version).unwrap();
    let physics = scenario::physics::read(&physics_chunk, physics_version).unwrap();
    let source = scenario::map::Map::parse(&map_chunk).unwrap();
    let side = source.side_a + source.side_b;
    let players = u32::try_from(PLAYER_COUNT_MAX).unwrap();
    let (tiles, vertices, visibility) = counts(side, players);
    let (mut tile_storage, mut heights, mut counters) = (
        vec![Tile::default(); tiles as usize],
        vec![0.0; vertices as usize],
        vec![0; visibility as usize],
    );
    let storage =
        Storage { tiles: &mut tile_storage, heights: &mut heights, visibility: &mut counters };
    let map = Map::load(&source, &data.terrain_classes, players, storage).unwrap();
    let grid = (side * side) as usize;
    let (mut stamp, mut cost, mut parent, mut state) =
        (vec![0; grid], vec![0; grid], vec![0; grid], vec![0; grid]);
    let (mut heap, mut parked) =
        (vec![(0, 0, 0); 1 << 16], vec![rts_engine::path::Parked::default(); 1 << 16]);
    let path = rts_engine::path::Storage {
        stamp: &mut stamp,
        cost: &mut cost,
        parent: &mut parent,
        state: &mut state,
        heap: &mut heap,
        parked: &mut parked,
    };
    let mut unit_tables = UnitTables::new();
    let rules = Rules {
        classes: &data.classes,
        combat: &data.tables,
        techs: &data.techs,
        catalog: game::effects::Catalog {
            calamities: &data.calamities,
            sets: &data.sets,
            ..game::effects::Catalog::empty()
        },
    };
    let mut stats = vec![Class::default(); PLAYER_COUNT_MAX * data.classes.len()];
    let tables = unit_tables.storage();
    let mut world =
        World::new(1, u8::try_from(players).unwrap(), map, rules, tables, &mut stats, path);
    world.set_behaviors(game::behavior::Behaviors { tables: data.scripts, stances: &data.stances });
    world.set_turrets(&data.turrets);
    if !strand {
        world.keep_cliff_strandings();
    }
    if as_saved {
        world.keep_as_saved();
    }
    world.trace_draws(traced);
    let loaded =
        game::original::load(&mut world, &players_chunk, Some(&physics), Some(&settings)).unwrap();
    then(&mut world, loaded)
}

/// Each campaign scenario played with its computer players (every player but the person, player
/// 1, and the world) for at least fifteen seconds, saved in the port's own format
/// (`game::save`) at the first tick from then on with no path search waiting, and played to
/// thirty seconds; then the save loaded into a fresh world on the same file, with computer
/// players made afresh, plays the rest with the same checksums tick by tick (the world's, which
/// holds the computer players' state, folded with `Computers::hash`). A waiting search is asked
/// for again on loading (`game::save`, as the original's `ReissuePendingPaths`), so a save
/// taken while one waits plays on differently by design; a campaign with none free is counted.
/// A load also cuts the sub-sector graph afresh (as `EEWorld::SetUpGame`), which may number and
/// link it otherwise than play's upkeep left it, so the unbroken game rebuilds it at the save too
/// (`game::save::rebuild_derived`).
fn every_campaign_saved_mid_game_plays_on_exactly(part: usize) {
    const CUT: u32 = 300;
    let paths = campaign_part(part);
    let Some(data) = data().filter(|_| !paths.is_empty()) else {
        eprintln!("no game/campaigns or game/data for part {part}; skipping");
        return;
    };
    let difficulty = game::computer::Difficulty::Medium;
    let computers = |world: &World<'_>| {
        let mask = ((1u32 << world.player_count()) - 1) & !0b11;
        game::computer::Computers::new(world, mask, &data.attributes, data.roster, difficulty)
    };
    let (mut resumed_count, mut busy) = (0u32, 0u32);
    for path in &paths {
        let file = fs::read(path).unwrap();
        let (saved, at, unbroken) = with_world(&data, &file, &mut |world, _| {
            let mut players = computers(world);
            let (mut sums, mut saved, mut at) = (Vec::new(), Vec::new(), None);
            for tick in 0..2 * CUT {
                if tick >= CUT && at.is_none() && world.paths().queue().is_empty() {
                    saved = vec![0u8; 1 << 25];
                    let length = game::save::save(world, &mut saved).unwrap();
                    saved.truncate(length as usize);
                    game::save::rebuild_derived(world);
                    at = Some(tick as usize);
                }
                world.step_with(&mut |w| players.step(w));
                sums.push(players.hash(world.checksum()));
            }
            (saved, at, sums)
        });
        let Some(at) = at else {
            busy += 1;
            continue;
        };
        let resumed = with_world(&data, &file, &mut |world, _| {
            game::save::load(world, &saved).unwrap();
            let mut players = computers(world);
            let mut sums = Vec::new();
            for _ in at..unbroken.len() {
                world.step_with(&mut |w| players.step(w));
                sums.push(players.hash(world.checksum()));
            }
            sums
        });
        let first = unbroken[at..].iter().zip(&resumed).position(|(a, b)| a != b);
        assert_eq!(first, None, "{}: saved at {at}, the first tick that differs", path.display());
        resumed_count += 1;
    }
    eprintln!(
        "{resumed_count} campaigns saved mid-game played on exactly; {busy} had a path search \
         waiting at every tick"
    );
    assert!(resumed_count * 2 > u32::try_from(paths.len()).unwrap(), "most campaigns");
}

in_parts! { every_campaign_saved_mid_game_plays_on_exactly:
    every_campaign_saved_mid_game_plays_on_exactly_0 0
    every_campaign_saved_mid_game_plays_on_exactly_1 1
    every_campaign_saved_mid_game_plays_on_exactly_2 2
    every_campaign_saved_mid_game_plays_on_exactly_3 3
    every_campaign_saved_mid_game_plays_on_exactly_4 4
    every_campaign_saved_mid_game_plays_on_exactly_5 5
    every_campaign_saved_mid_game_plays_on_exactly_6 6
    every_campaign_saved_mid_game_plays_on_exactly_7 7
}

/// The ticks after a load over which [`loaded_world_matches`] keeps comparing the two worlds:
/// what a load leaves to be built when first needed must be built as play built it.
const COMPARED_TICKS: u32 = 20;

/// Saves `unbroken`, loads the save into `fresh` and compares the two worlds field by field
/// (`game::save::compare`), then plays both on with computer players and compares them after
/// every tick for [`COMPARED_TICKS`], then for `then_ticks` more compares their checksums (the
/// world's, folded with the computer players' state) after every tick. What a load builds
/// afresh by design is rebuilt in `unbroken` at the save (`game::save::rebuild_derived`).
/// Returns a line per differing field at the first tick any differs, empty when none.
fn loaded_world_matches<'d>(
    unbroken: &mut World<'_>,
    unbroken_players: &mut game::computer::Computers<'d>,
    fresh: &mut World<'_>,
    (computers, then_ticks): (&dyn Fn(&World<'_>) -> game::computer::Computers<'d>, u32),
) -> Vec<String> {
    let mut saved = vec![0u8; 1 << 25];
    let length = game::save::save(unbroken, &mut saved).unwrap();
    game::save::rebuild_derived(unbroken);
    game::save::load(fresh, &saved[..length as usize]).unwrap();
    let mut players = computers(fresh);
    for after in 0..=COMPARED_TICKS {
        if after > 0 {
            unbroken.step_with(&mut |w| unbroken_players.step(w));
            fresh.step_with(&mut |w| players.step(w));
        }
        let mut fields = Vec::new();
        game::save::compare::differences(unbroken, fresh, &mut |field, slot| {
            fields.push((field, slot));
        });
        let mut kinds = std::collections::BTreeMap::new();
        for (field, slot) in fields {
            let detail = if field == "unit" {
                unit_difference(&unbroken.units()[slot as usize], &fresh.units()[slot as usize])
            } else {
                String::new()
            };
            let kind = kinds.entry(field).or_insert((0u32, format!("slot {slot} {detail}")));
            kind.0 += 1;
        }
        if !kinds.is_empty() {
            let lines = kinds.into_iter().map(|(field, (count, first))| {
                format!("{after} ticks after loading: {field} in {count}, first {first}")
            });
            return lines.collect();
        }
        // The digest walks the same fields, bit for bit; now and then, as it is slow.
        if after % COMPARED_TICKS == 0 {
            let (was, is) = (Digest::of(unbroken), Digest::of(fresh));
            let parts: Vec<_> = was.differing(&is).collect();
            if !parts.is_empty() {
                return vec![format!("{after} ticks after loading: the digest in {parts:?}")];
            }
        }
    }
    for after in COMPARED_TICKS + 1..=COMPARED_TICKS + then_ticks {
        unbroken.step_with(&mut |w| unbroken_players.step(w));
        fresh.step_with(&mut |w| players.step(w));
        let (was, is) =
            (unbroken_players.hash(unbroken.checksum()), players.hash(fresh.checksum()));
        if was != is {
            return vec![format!("{after} ticks after loading: the checksum {was:x} / {is:x}")];
        }
    }
    let parts: Vec<_> = Digest::of(unbroken)
        .differing(&Digest::of(fresh))
        .map(|part| format!("{part:?}"))
        .collect();
    if parts.is_empty() { parts } else { vec![format!("at the end, the digest in {parts:?}")] }
}

/// The fields two units differ in, from their debug forms: `unbroken / loaded`, a line each.
fn unit_difference(a: &Unit, b: &Unit) -> String {
    let (a, b) = (format!("{a:#?}"), format!("{b:#?}"));
    let lines = a.lines().zip(b.lines()).filter(|(x, y)| x != y);
    lines.map(|(x, y)| format!("[{} / {}]", x.trim(), y.trim())).collect::<Vec<_>>().join(" ")
}

/// Each campaign scenario played with its computer players and saved at several cuts (the
/// first tick at or after each with no path search waiting, as in
/// `every_campaign_saved_mid_game_plays_on_exactly`), loaded into a fresh world on the same
/// file: the loaded world equals the unbroken one field by field, saved state and derived
/// indexes alike (`game::save::compare`), at the load and after each of the next
/// [`COMPARED_TICKS`] ticks, once what a load builds afresh by design is rebuilt in the
/// unbroken world too (`game::save::rebuild_derived`).
fn every_campaign_loads_into_the_world_it_left(part: usize) {
    const CUTS: [u32; 3] = [40, 300, 700];
    let paths = campaign_part(part);
    let Some(data) = data().filter(|_| !paths.is_empty()) else {
        eprintln!("no game/campaigns or game/data for part {part}; skipping");
        return;
    };
    let computers = |world: &World<'_>| {
        let mask = ((1u32 << world.player_count()) - 1) & !0b11;
        let difficulty = game::computer::Difficulty::Medium;
        game::computer::Computers::new(world, mask, &data.attributes, data.roster, difficulty)
    };
    let (mut compared, mut failures) = (0u32, Vec::new());
    for path in &paths {
        let file = fs::read(path).unwrap();
        with_world(&data, &file, &mut |world, _| {
            let mut players = computers(world);
            let mut cuts = CUTS.iter().peekable();
            for _ in 0..CUTS[CUTS.len() - 1] + 100 {
                let due = cuts.peek().is_some_and(|cut| world.tick() >= **cut);
                if due && world.paths().queue().is_empty() {
                    cuts.next();
                    let tick = world.tick();
                    let found = with_world(&data, &file, &mut |fresh, _| {
                        loaded_world_matches(world, &mut players, fresh, (&computers, 0))
                    });
                    compared += 1;
                    if !found.is_empty() {
                        failures.push(format!(
                            "{} at {tick}:\n  {}",
                            path.display(),
                            found.join("\n  ")
                        ));
                    }
                }
                world.step_with(&mut |w| players.step(w));
            }
        });
    }
    eprintln!("{compared} saves of {} campaigns compared field by field", paths.len());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(compared > u32::try_from(paths.len()).unwrap(), "most campaigns at more than one cut");
}

in_parts! { every_campaign_loads_into_the_world_it_left:
    every_campaign_loads_into_the_world_it_left_0 0
    every_campaign_loads_into_the_world_it_left_1 1
    every_campaign_loads_into_the_world_it_left_2 2
    every_campaign_loads_into_the_world_it_left_3 3
    every_campaign_loads_into_the_world_it_left_4 4
    every_campaign_loads_into_the_world_it_left_5 5
    every_campaign_loads_into_the_world_it_left_6 6
    every_campaign_loads_into_the_world_it_left_7 7
}

/// The ticks each of the user's saved games plays on after it is saved in the port's own format
/// and loaded again, compared by checksum after every tick: 2,000 passed too (2026-12-14), but
/// held the part with the largest game for a quarter of an hour inside the full suite.
const OWN_FORMAT_TICKS: u32 = 1000;

/// Each of the user's original saved games (`game/saves/original`, named by index only),
/// loaded and played with the file's computer players to the first tick with no path search
/// waiting, saved in the port's own format (`game::save`) and loaded into a fresh world on the
/// same file: the two worlds agree field by field (`game::save::compare`) at the load and for
/// [`COMPARED_TICKS`] ticks, and then play [`OWN_FORMAT_TICKS`] more with the same checksums,
/// the computer players giving both the same orders.
fn every_saved_game_loads_into_the_world_it_left(part: usize) {
    assert!(part < PARTS, "part {part} of {PARTS}");
    let paths = original_saves();
    let Some(data) = data().filter(|_| !paths.is_empty()) else {
        eprintln!("no original saved games under game/saves/original; skipping");
        return;
    };
    let computers = |world: &World<'_>| {
        let difficulty = game::computer::Difficulty::Medium;
        let mask = world.computer_slots();
        game::computer::Computers::new(world, mask, &data.attributes, data.roster, difficulty)
    };
    let (mut compared, mut busy, mut failures) = (0u32, 0u32, Vec::new());
    for (index, path) in paths.iter().enumerate().skip(part).step_by(PARTS) {
        let file = fs::read(path).unwrap();
        with_world(&data, &file, &mut |world, _| {
            let mut players = computers(world);
            for _ in 0..200 {
                if world.paths().queue().is_empty() {
                    break;
                }
                world.step_with(&mut |w| players.step(w));
            }
            if !world.paths().queue().is_empty() {
                busy += 1;
                return;
            }
            let tick = world.tick();
            let found = with_world(&data, &file, &mut |fresh, _| {
                loaded_world_matches(world, &mut players, fresh, (&computers, OWN_FORMAT_TICKS))
            });
            compared += 1;
            if !found.is_empty() {
                failures.push(format!("save {index} at {tick}:\n  {}", found.join("\n  ")));
            }
        });
    }
    eprintln!("{compared} saves round-tripped in the port's own format; {busy} always searching");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

in_parts! { every_saved_game_loads_into_the_world_it_left:
    every_saved_game_loads_into_the_world_it_left_0 0
    every_saved_game_loads_into_the_world_it_left_1 1
    every_saved_game_loads_into_the_world_it_left_2 2
    every_saved_game_loads_into_the_world_it_left_3 3
    every_saved_game_loads_into_the_world_it_left_4 4
    every_saved_game_loads_into_the_world_it_left_5 5
    every_saved_game_loads_into_the_world_it_left_6 6
    every_saved_game_loads_into_the_world_it_left_7 7
}

/// The buildings of the user's original saved games stand where `game::units` places a building
/// made in play (`FlattenGroundUnderBuilding_0061d80b`): of those two tiles wide or more on dry
/// ground, nearly every one a hundredth above its footprint's low vertex, the few others being
/// ones whose ground a later neighbour levelled again.
#[test]
fn saved_buildings_stand_a_hundredth_above_their_ground() {
    let paths = original_saves();
    let Some(data) = data().filter(|_| !paths.is_empty()) else {
        eprintln!("no game/saves/original or game/data; skipping");
        return;
    };
    let (mut level, mut other) = (0u32, 0u32);
    for path in &paths {
        with_world(&data, &fs::read(path).unwrap(), &mut |world, _| {
            for unit in world.units().iter().filter(|u| u.alive && !u.held) {
                let class = world.class(unit.class).unwrap();
                if !game::units::levels_ground(unit.class, class.unit_class, class.tile_size) {
                    continue;
                }
                let corner = game::units::footprint_corner((unit.x, unit.y), class.tile_size);
                let ground = world.map().vertex_height(corner.0, corner.1).unwrap();
                let stands = unit.z == ground + game::units::BUILDING_LIFT;
                if ground >= 0.0 {
                    (level, other) = (level + u32::from(stands), other + u32::from(!stands));
                }
            }
        });
    }
    eprintln!("{} saves: {level} buildings a hundredth up, {other} not", paths.len());
    assert!(level > other * 9, "{level} as placed, {other} not");
}

/// Every unit and body of the user's original saved games can be shown as it is loaded and
/// after a second of play: the view asks each for its pitch and roll before the first frame.
#[test]
fn every_saved_unit_shows_its_attitude() {
    let paths = original_saves();
    let Some(data) = data().filter(|_| !paths.is_empty()) else {
        eprintln!("no game/saves/original or game/data; skipping");
        return;
    };
    let (mut shown, mut bodies) = (0u32, 0u32);
    for path in &paths {
        with_world(&data, &fs::read(path).unwrap(), &mut |world, _| {
            for _ in 0..2 {
                for unit in world.units() {
                    let class = world.class(unit.class).unwrap();
                    let (pitch, roll) = game::flight::shown_attitude(unit, class);
                    assert!(pitch.is_finite() && roll.is_finite(), "unit {}", unit.id);
                    (shown, bodies) = (shown + 1, bodies + u32::from(!unit.alive));
                }
                (0..20).for_each(|_| world.step());
            }
        });
    }
    eprintln!("{} saves: {shown} units shown, {bodies} of them bodies", paths.len());
    assert!(bodies > 0, "some save holds a body");
}

/// The way each Airport's runway runs, in the user's original saved games (`+0x26c`, step 5's
/// ninth word), is the way the port works out from its tile, which its own saves write.
#[test]
fn every_saved_airport_s_runway_runs_as_the_port_has_it() {
    use scenario::players_fields::ComplexUnit;
    let paths = original_saves();
    let Some(data) = data().filter(|_| !paths.is_empty()) else {
        eprintln!("no game/saves/original or game/data; skipping");
        return;
    };
    let (mut alike, mut apart) = (0u32, 0u32);
    for (index, path) in paths.iter().enumerate() {
        let file = fs::read(path).unwrap();
        let (chunk, _) = unpacked(&file, scenario::ChunkKind::Players);
        let fields = scenario::players_fields::read(&chunk).unwrap();
        let mut words = std::collections::BTreeMap::new();
        for player in fields.players.iter() {
            for unit in player.player.roster.buckets.iter().flat_map(|bucket| bucket.iter()) {
                if let Some(complex) = unit.complex_unit {
                    let word = complex.words_210[ComplexUnit::RUNWAY_AT];
                    words.insert(unit.rts.unit_id, word);
                }
            }
        }
        with_world(&data, &file, &mut |world, _| {
            for unit in world.units().iter().filter(|unit| unit.alive) {
                let Some(runs) = world.runway_layout(unit) else { continue };
                let same = words.get(&unit.id) == Some(&u32::from(runs));
                if !same {
                    eprintln!("save {index}: unit {} {:?}, {runs}", unit.id, words.get(&unit.id));
                }
                (alike, apart) = (alike + u32::from(same), apart + u32::from(!same));
            }
        });
    }
    eprintln!("{} saves: {alike} airports alike, {apart} not", paths.len());
    assert_eq!(apart, 0, "the file's own word");
}

/// What a world holds that a saved game keeps: the clock, each living unit's id, whether it is
/// held, its place when it is not, its hit points, and each player's stockpile.
type Kept = (u32, Vec<(u32, bool, (f32, f32), u32)>, Vec<[i32; 7]>);

fn kept(world: &World<'_>) -> Kept {
    let units = world
        .units()
        .iter()
        .filter(|u| u.alive)
        .map(|u| (u.id, u.held, if u.held { (0.0, 0.0) } else { (u.x, u.y) }, u.hit_points))
        .collect();
    let stockpiles = (0..world.player_count()).map(|p| world.player(p).unwrap().stockpile);
    (world.tick(), units, stockpiles.collect())
}

/// `world` written back over `file`, the saved game it was loaded from, as the original's saved
/// game: its players chunk (`game::original::save_players`), its world and multiplayer chunks'
/// settings and clock, the other chunks as they were.
fn save_original(world: &World<'_>, file: &[u8]) -> (Vec<u8>, game::original::Saved) {
    let (players, _) = unpacked(file, scenario::ChunkKind::Players);
    let (mut world_chunk, world_version) = unpacked(file, scenario::ChunkKind::World);
    let (mut physics_chunk, physics_version) = unpacked(file, scenario::ChunkKind::Other(8));
    let room = players.len() * 2 + (1 << 20);
    let (mut scratch, mut out) = (vec![0u8; room], vec![0u8; room]);
    let saved = game::original::save_players(world, &players, &mut scratch, &mut out).unwrap();
    out.truncate(saved.length as usize);
    game::original::save_settings(world, &mut world_chunk, world_version).unwrap();
    game::original::save_clock(world, &mut physics_chunk, physics_version).unwrap();
    let bodies = [
        (scenario::ChunkKind::Players, &out[..]),
        (scenario::ChunkKind::World, &world_chunk[..]),
        (scenario::ChunkKind::Other(8), &physics_chunk[..]),
    ];
    let mut written = vec![0u8; file.len() + out.len() + world_chunk.len() + physics_chunk.len()];
    let length = scenario::replace_chunks(file, &bodies, &mut written).unwrap();
    written.truncate(length as usize);
    (written, saved)
}

/// Each campaign scenario as a saved game ninety seconds in, played a second more, then
/// written as the original's saved game (`save_original`) and loaded again: the scenario reader
/// reads every chunk, the clock is where play left it, and every living unit is back with its
/// id, on the map or held as it was, complex units exactly where they stood and plain ones on
/// their tile, with its hit points to one point of rounding, and each stockpile as it was. The
/// complex units standing off their tile's centre are counted: their transformation places them.
#[test]
fn every_campaign_saves_and_loads_back() {
    let paths = campaign_paths();
    let Some(data) = data().filter(|_| !paths.is_empty()) else {
        eprintln!("no game/campaigns or game/data; skipping");
        return;
    };
    let (mut off_centre, mut units, mut removed) = (0u32, 0u32, 0u32);
    for path in &paths {
        let file = as_saved_game(&fs::read(path).unwrap(), 90_000.0);
        let (written, before, saved) = with_world(&data, &file, &mut |world, _| {
            let off = world.units().iter().filter(|u| !u.held && off_tile_centre(u)).count();
            off_centre += u32::try_from(off).unwrap();
            (0..rts_engine::time::TICKS_PER_SECOND).for_each(|_| world.step());
            let (written, saved) = save_original(world, &file);
            (written, kept(world), saved)
        });
        let parsed = scenario::Scenario::parse(&written).unwrap();
        assert!(parsed.chunks().all(|c| c.is_ok()), "{}", path.display());
        assert_eq!(saved.unwritten, 0, "{}", path.display());
        let after = with_world(&data, &written, &mut |world, loaded| {
            assert_eq!(loaded.refused, 0, "{}", path.display());
            kept(world)
        });
        assert_eq!((after.0, &after.2), (before.0, &before.2), "{}", path.display());
        assert_eq!(after.1.len(), before.1.len(), "{}: the living units", path.display());
        for (unit, again) in before.1.iter().zip(&after.1) {
            assert_eq!((unit.0, unit.1, unit.2), (again.0, again.1, again.2), "{}", path.display());
            assert!(unit.3.abs_diff(again.3) <= 1, "{}: {unit:?} {again:?}", path.display());
        }
        units += u32::try_from(after.1.len()).unwrap();
        removed += saved.removed;
    }
    eprintln!(
        "{} campaigns saved and loaded back: {units} living units, {removed} dead ones emptied; \
         {off_centre} units stood off their tile's centre when first loaded",
        paths.len()
    );
    assert!(off_centre > 0, "the transformations place units within their tiles");
}

/// The user's original saved games (`game/saves/original`, named by index only), sorted.
fn original_saves() -> Vec<PathBuf> {
    let saves = fs::read_dir(root().join("saves/original")).into_iter().flatten().flatten();
    let mut paths: Vec<PathBuf> = saves.map(|e| e.path()).collect();
    paths.retain(|path| fs::read(path).is_ok_and(|bytes| original_saved_game(&bytes)));
    paths.sort();
    paths
}

/// The step of a resumed game's set-up a recorded draw belongs to, in the original's order: 0 the
/// players' trees (`CreatePlayers_0052f327`), 1 the towns' patrol points (the end of
/// `EEPlayer::Update`, 0055a48b), 2 the computer players' restarts and the herds of player 0
/// (`SetUpGame` 0052e7c8, `RestartLoadedGame_0065f4c6`), told apart by the source that drew.
///
/// Once a restart has drawn all the rest is step 2: `AssignTowns` (0055618a), which follows the
/// set-up's restarts, may make points too.
fn resumed_step(file: &str, last: u32) -> u32 {
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
    match name {
        _ if last == 2 => 2,
        "new_epoch.rs" => 0,
        "military.rs" if last == 0 => 0,
        "start.rs" => 1,
        _ => 2,
    }
}

/// A game the original saved in play goes on from the file's generator word, and its set-up
/// draws from it in the original's order: the epochs of each player's tree (`CreatePlayers`
/// 0052f327: a computer player's favorites, a person's catch-up of each computer player in a
/// slot below, 00431533), then three draws for each town point made (`CreatePoint_00552947`, at
/// the end of `EEPlayer::Update` 0055a091), then the computer players' restarts and the loose
/// herds (0052e7c8, 0065f4c6). The number of catch-ups and the points' draws are worked out from
/// the file and the points; the word the world ends with is the file's, that many draws on. What
/// a recording of a resumed game would say is not known: there is none (`notes/parity.md`).
#[test]
fn every_saved_game_s_set_up_draws_from_its_word_in_order() {
    let paths = original_saves();
    let Some(data) = data().filter(|_| !paths.is_empty()) else {
        eprintln!("no original saved games under game/saves/original; skipping");
        return;
    };
    let (mut games, mut with_computers) = (0u32, 0u32);
    for (index, path) in paths.iter().enumerate() {
        let file = fs::read(path).unwrap();
        if !in_play(&file) {
            continue;
        }
        let (physics, version) = unpacked(&file, scenario::ChunkKind::Other(8));
        let word = scenario::physics::read(&physics, version).unwrap().random_state;
        let (players_chunk, _) = unpacked(&file, scenario::ChunkKind::Players);
        // In slot order: the slot, whether a computer player, and the epochs its tree replays.
        let mut seats: Vec<(u32, bool, u32)> = Vec::new();
        let summary = scenario::players::read(
            &players_chunk,
            &mut |player| {
                // The epochs to the starting one (005bc54d), then those the stored list adds, 0 to
                // the current one (005bc1f2, 005bb8c5), each once (005bde0f).
                let reached = player.starting_epoch.max(player.epoch);
                let highest = player.tree.map_or(13, |tree| tree.highest_epoch);
                let epochs = reached.map_or(0, |epoch| epoch.min(highest) + 1);
                seats.push((player.index, player.computer.is_some(), epochs));
            },
            &mut |_| {},
        )
        .unwrap();
        seats.retain(|seat| seat.0 >= 1 && seat.0 < summary.players_in_use);
        let computers = seats.iter().filter(|seat| seat.1).count();
        let catch_ups: u32 = seats
            .iter()
            .filter(|seat| !seat.1)
            .map(|person| {
                let below = seats.iter().filter(|seat| seat.1 && seat.0 < person.0).count();
                person.2 * u32::try_from(below).unwrap()
            })
            .sum();
        let (steps, catch_up_draws, total) =
            with_world_traced(&data, &file, (true, false, true), &mut |world, _| {
                let none = game::draws::Draw { tick: 0, file: "", line: 0, count: 0, state: 0 };
                let mut draws = vec![none; game::draws::DRAWS_MAX];
                let (kept, dropped) = world.take_draws(&mut draws);
                draws.truncate(kept as usize);
                let mut runs: Vec<(&str, u32)> = Vec::new();
                for draw in &draws {
                    match runs.last_mut() {
                        Some(run) if run.0 == draw.file => run.1 += draw.count,
                        _ => runs.push((draw.file, draw.count)),
                    }
                }
                eprintln!("save {index}: draws {runs:?}, {dropped} more");
                let mut random = rts_engine::random::Random::with_state(word);
                let (mut steps, mut catch_ups, mut last) = ([0u32; 3], 0u32, 0u32);
                for draw in &draws {
                    for _ in 0..draw.count {
                        random.next_in_series();
                    }
                    assert_eq!(random.state(), draw.state, "save {index}: {draw:?} follows");
                    let step = resumed_step(draw.file, last);
                    assert!(step >= last, "save {index}: {draw:?} after step {last}");
                    last = step;
                    steps[step as usize] += draw.count;
                    if draw.file.ends_with("new_epoch.rs") {
                        catch_ups += draw.count;
                    }
                }
                for _ in 0..dropped {
                    random.next_in_series();
                }
                assert_eq!(world.random_state(), random.state(), "save {index}: nothing else");
                let points = u32::try_from(world.town_points().len()).unwrap();
                // A point is three draws; one may have gone since, as the start's `AssignTowns`
                // (0055618a) merges two towns by a building neither held.
                if dropped == 0 {
                    assert_eq!(steps[1] % 3, 0, "save {index}: three draws a point");
                }
                if dropped == 0 && steps[2] == 0 {
                    assert!(steps[1] >= 3 * points, "save {index}: every point was drawn for");
                }
                eprintln!("save {index}: {points} town points at once");
                steps[2] += dropped;
                (steps, catch_ups, steps.iter().sum::<u32>())
            });
        eprintln!(
            "save {index}: {computers} computer players, {total} draws from the file's word: \
             {} for the trees ({catch_up_draws} catch-ups), {} for the towns, {} after",
            steps[0], steps[1], steps[2]
        );
        assert_eq!(catch_up_draws, catch_ups, "save {index}: a catch-up an epoch");
        games += 1;
        with_computers += u32::from(computers > 0);
    }
    eprintln!("{games} games saved in play, {with_computers} with computer players");
    assert!(games == 0 || with_computers > 0, "a game with computer players among them");
}

/// Each player's statistics, air traffic queues and herds in `written`, a saved game loaded and
/// written back at once, are the `file`'s own: every row and pair, every airport with its
/// airplanes in their order, every herd with its members.
fn own_records_kept(index: usize, file: &[u8], written: &[u8]) {
    let (before, _) = unpacked(file, scenario::ChunkKind::Players);
    let (after, _) = unpacked(written, scenario::ChunkKind::Players);
    let before = scenario::players_fields::read(&before).unwrap();
    let after = scenario::players_fields::read(&after).unwrap();
    assert_eq!(after.players.count(), before.players.count(), "save {index}");
    for (slot, (old, new)) in before.players.iter().zip(after.players.iter()).enumerate() {
        let (old, new) = (old.player, new.player);
        for (row, (a, b)) in old.statistics.rows.iter().zip(new.statistics.rows.iter()).enumerate()
        {
            let pairs = |r: &scenario::players_fields::StatisticsRow<'_>| {
                (r.word, r.flag, r.pairs.iter().collect::<Vec<_>>())
            };
            assert_eq!(pairs(&b), pairs(&a), "save {index} player {slot} row {row}");
        }
        for (kind, (a, b)) in old.air_traffic.iter().zip(new.air_traffic.iter()).enumerate() {
            let queues = |t: &scenario::players_fields::AirTraffic<'_>| {
                let keys = t.keys.iter().map(|k| (k.key, k.pairs.iter().collect::<Vec<_>>()));
                (keys.collect::<Vec<_>>(), t.words)
            };
            assert_eq!(queues(&b), queues(&a), "save {index} player {slot} control {kind}");
        }
        let herds = |p: &scenario::players_fields::PlayerBody<'_>| {
            p.objectives.iter().map(|h| format!("{h:?}")).collect::<Vec<_>>()
        };
        assert_eq!(herds(&new), herds(&old), "save {index} player {slot} herds");
        let told = |p: &scenario::players_fields::PlayerBody<'_>| {
            let levels = p.upgrades.upgrades.iter().map(|u| (u.class_id, u.levels));
            let queues = p.improvements.iter().map(|q| (q.key, q.value, q.items));
            // A load sets a healing wonder's countdown full again, and shows the fresh events.
            let words = (p.words_a44, p.word_a30, p.roster.flag_467, p.floats[0], p.bytes);
            let events = p.events.iter().map(|e| (e.words, e.float, e.tail));
            let queues = (queues.collect::<Vec<_>>(), events.collect::<Vec<_>>());
            let queues = format!("{queues:?}");
            (levels.collect::<Vec<_>>(), queues, words, p.table.cells.iter().collect::<Vec<_>>())
        };
        assert_eq!(told(&new), told(&old), "save {index} player {slot}");
    }
}

/// Each of the user's original saved games loaded, written back at once as the original's saved
/// game (`save_original`) and loaded again into a fresh world: the two worlds agree on every
/// field the port keeps (`game::save::compare::differences`, the units field by field), and
/// the file written lists every living unit (none left unwritten). What differs is the port's
/// writer's fault, since nothing has played between the two loads.
fn every_saved_game_round_trips(part: usize) {
    assert!(part < PARTS, "part {part} of {PARTS}");
    let paths = original_saves();
    let Some(data) = data().filter(|_| !paths.is_empty()) else {
        eprintln!("no original saved games under game/saves/original; skipping");
        return;
    };
    let mut compared = 0u32;
    for (index, path) in paths.iter().enumerate().skip(part).step_by(PARTS) {
        let file = fs::read(path).unwrap();
        // The load's strandings (0043d8ed) are kept off: the file is compared with what it holds.
        let (world_chunk, world_version) = unpacked(&file, scenario::ChunkKind::World);
        let counter = scenario::world::read(&world_chunk, world_version).unwrap().town_counter;
        let fields = with_world_loaded(&data, &file, (false, in_play(&file)), &mut |first, _| {
            // A load numbers the towns it rebuilds after the file's last town id, as the
            // original's does (`game::world_options`), so a file written with the counter they
            // left would be numbered later again: the file written keeps the file's own counter,
            // so the second load numbers its towns as the first did.
            let options = first.options();
            first.set_options(game::world_options::WorldOptions {
                town_counter: counter,
                ..options
            });
            let (written, saved) = save_original(first, &file);
            first.set_options(options);
            assert_eq!(saved.unwritten, 0, "save {index}");
            own_records_kept(index, &file, &written);
            game::save::rebuild_derived(first);
            with_world_loaded(&data, &written, (false, in_play(&written)), &mut |again, loaded| {
                assert_eq!(loaded.refused, 0, "save {index}");
                game::save::rebuild_derived(again);
                let mut kinds = std::collections::BTreeMap::new();
                game::save::compare::differences(first, again, &mut |field, slot| {
                    // A load loses the researches that wait, so the next has none to shut
                    // (`game::research`): the record has no room for them.
                    // The searches a load asks for again (`World::reissue_loaded_paths`) are
                    // counted, and one that is found leaves the next load none to ask for.
                    let clocks = |w: &World<'_>| (w.tick(), w.now_milliseconds(), w.random_state());
                    let counted = field == "searches";
                    // How far a search that waits has come is not saved, only its goal.
                    let waits = ["shut", "paths", "parked path tiles"];
                    if waits.contains(&field) || counted && clocks(first) == clocks(again) {
                        return;
                    }
                    // An attack goal the port cannot keep (its target gone) counts for its
                    // owner's war at the first load, as in the original, and is not there to be
                    // written (`game::war`'s gap), so the counts may part; the states may not.
                    let states = |w: &World<'_>| {
                        (0..w.player_count()).map(|p| w.war_state(p)).collect::<Vec<_>>()
                    };
                    if field == "wars" && states(first) == states(again) {
                        return;
                    }
                    // A file at tick 0 starts its towns' points anew, past the serials it
                    // keeps: the port numbers them as it loads, where the original's first tick
                    // does (`World::reserve_town_point_serials`), so each load's are later.
                    let numbered = ["serials", "patrols", "owner_lists"].contains(&field);
                    if numbered && first.tick() == 0 && !first.town_points().is_empty() {
                        let tiles = |w: &World<'_>| {
                            w.town_points().iter().map(|p| (p.owner, p.tile)).collect::<Vec<_>>()
                        };
                        assert_eq!(tiles(first), tiles(again), "save {index}: the same points");
                        return;
                    }
                    let detail = if field == "unit" {
                        let at = slot as usize;
                        let (unit, back) = (&first.units()[at], &again.units()[at]);
                        let (unit, back) = (kept_fields(unit), kept_fields(back));
                        let parted = unit.iter().filter(|(name, value)| back[*name] != **value);
                        let parted = parted.filter(|(name, v)| !cut_short(name, v, &back[*name]));
                        let parted: Vec<_> = parted
                            .map(|(name, value)| format!("{value} / {}", back[name]))
                            .collect();
                        if parted.is_empty() {
                            return;
                        }
                        parted.join(" ")
                    } else {
                        String::new()
                    };
                    kinds.entry(field).or_insert((0u32, format!("slot {slot} {detail}"))).0 += 1;
                });
                kinds
            })
        });
        assert!(fields.is_empty(), "save {index}: {fields:?}");
        compared += 1;
    }
    eprintln!("{compared} saves written back and loaded again with every field the same");
}

in_parts! { every_saved_game_round_trips:
    every_saved_game_round_trips_0 0
    every_saved_game_round_trips_1 1
    every_saved_game_round_trips_2 2
    every_saved_game_round_trips_3 3
    every_saved_game_round_trips_4 4
    every_saved_game_round_trips_5 5
    every_saved_game_round_trips_6 6
    every_saved_game_round_trips_7 7
}

/// Whether a unit stands anywhere but its tile's centre.
fn off_tile_centre(unit: &Unit) -> bool {
    let (x, y) = unit.tile();
    (unit.x, unit.y) != (x as f32 + 0.5, y as f32 + 0.5)
}

/// Every campaign scenario with a unit added for player 1 (`scenario::players::add_unit`, a
/// copy of the class of its first simple and of its first complex unit, on the tile of its
/// last unit on the map), written back packed, loads into a world with every unit, the two new
/// ones included, placed and none refused.
#[test]
fn every_campaign_loads_with_added_units() {
    let paths = campaign_paths();
    let Some(data) = data().filter(|_| !paths.is_empty()) else {
        eprintln!("no game/campaigns or game/data; skipping");
        return;
    };
    for path in &paths {
        let file = fs::read(path).unwrap();
        let (mut players, _) = unpacked(&file, scenario::ChunkKind::Players);
        let mut units = Vec::new();
        scenario::players::read(&players, &mut |_| {}, &mut |u| units.push(u)).unwrap();
        let on_map: Vec<_> = units.iter().filter(|u| u.tile_x >= 0 && u.tile_y >= 0).collect();
        let tile = on_map.last().map(|u| (u.tile_x, u.tile_y)).unwrap();
        let mut added = 0u32;
        for complex in [false, true] {
            let Some(template) = on_map.iter().find(|u| u.complex == complex) else { continue };
            let mut out = vec![0u8; players.len() + 4096];
            let new = scenario::players::add_unit(&players, (1, template.class_id), tile, &mut out)
                .unwrap()
                .unwrap();
            out.truncate(new.length as usize);
            players = out;
            added += 1;
        }
        let written = with_players(&file, &players);
        let before = resume(&data, &as_saved_game(&file, 0.0)).loaded;
        let loaded = resume(&data, &as_saved_game(&written, 0.0)).loaded;
        assert_eq!(loaded.refused, 0, "{}", path.display());
        assert_eq!(
            loaded.placed,
            before.placed + added,
            "{}: the new units stand on the map",
            path.display()
        );
    }
}

/// The scenario `file` with its players chunk replaced, every chunk packed as the game packs.
fn with_players(file: &[u8], players: &[u8]) -> Vec<u8> {
    let parsed = scenario::Scenario::parse(file).unwrap();
    let mut bodies = Vec::new();
    for chunk in parsed.chunks().map(Result::unwrap) {
        let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
        chunk.read_into(&mut body).unwrap();
        if chunk.kind == scenario::ChunkKind::Players {
            body = players.to_vec();
        }
        bodies.push((chunk, body));
    }
    let chunks: Vec<scenario::Chunk<'_>> =
        bodies.iter().map(|(c, b)| scenario::Chunk { body: b, ..*c }).collect();
    let needed =
        4 + parsed.header_bytes.len() + bodies.iter().map(|(_, b)| 16 + b.len()).sum::<usize>();
    let mut output = vec![0u8; needed * 2 + 4096];
    let length = scenario::write_packed(parsed.header_bytes, &chunks, &mut output).unwrap();
    output.truncate(length as usize);
    output
}

/// `items` encoded as a list in a buffer of its own, leaked for the test's life.
fn leaked_list<T: scenario::persist::Field<'static>>(
    items: &[T],
) -> scenario::persist::List<'static, T> {
    let bytes: u32 = items.iter().map(|i| scenario::persist::measure(i).unwrap()).sum();
    let buffer: &'static mut [u8] = vec![0u8; bytes as usize].leak();
    scenario::persist::List::encode(items, buffer).unwrap()
}

/// An id no unit of any file has.
const NO_UNIT: u32 = 0x7fff_fff0;

/// `body`, a players chunk, with the goal queue 0 of unit `id` of player slot `slot` holding
/// only a patrol whose path point (`EEUGPatrol`'s second word) is no unit, so it fails to
/// resolve (`EEUGPatrol::RepairPointers` 00615867); `None` when the unit keeps no goal queue.
fn with_broken_patrol(body: &'static [u8], slot: usize, id: u32) -> Option<Vec<u8>> {
    use scenario::players_fields::{self as fields, Goal, GoalBase, GoalFields};
    let mut chunk = fields::read(body).unwrap();
    let mut players: Vec<fields::Player<'static>> = chunk.players.iter().collect();
    let mut player = players[slot];
    let mut roster = player.player.roster;
    let mut found = false;
    for bucket in &mut roster.buckets {
        let mut units: Vec<fields::Unit<'static>> = bucket.iter().collect();
        let Some(unit) = units.iter_mut().find(|u| u.rts.unit_id == id) else { continue };
        let mut complex = unit.complex_unit?;
        let mut queues: Vec<fields::GoalQueue<'static>> = complex.goal_queues.iter().collect();
        let base =
            GoalBase { word_8: 0, flag_1c: 1, id: NO_UNIT, flag_1d: 0, word_c: 0, word_10: 0 };
        let patrol = GoalFields::Patrol { first: u32::MAX, second: NO_UNIT, flag: 1 };
        queues.first_mut()?.goals = leaked_list(&[Goal { kind: 9, base, fields: patrol }]);
        complex.goal_queues = leaked_list(&queues);
        unit.complex_unit = Some(complex);
        *bucket = leaked_list(&units);
        found = true;
        break;
    }
    if !found {
        return None;
    }
    player.player.roster = roster;
    players[slot] = player;
    let bytes: u32 = players.iter().map(|p| scenario::persist::measure(p).unwrap()).sum();
    let buffer: &'static mut [u8] = vec![0u8; bytes as usize].leak();
    chunk.players = scenario::persist::Run::encode(&players, buffer).unwrap();
    let mut out = vec![0u8; fields::bytes(&chunk).unwrap() as usize];
    let written = fields::write(&chunk, &mut out).unwrap();
    out.truncate(written as usize);
    Some(out)
}

/// The set-up's patrols (`CreatePatrolGroupsForUnits_0055c631`, `notes/world.md` 7), which no
/// file of the user's data exercises (none holds a patrol goal): a campaign scenario whose
/// person's unit (player 1, no AI) has its goal queue 0 replaced by a patrol whose path point is
/// gone. Loaded at time 0, the patrol fails to resolve, so the load empties the queue and lists
/// the unit, and the set-up, before the start, gives a unit standing in a town with a patrol
/// group that town's patrol (or, a class without the Patrol button, a walk to the point). The first
/// scenario and unit of a patrolling class that stand in such a town are taken.
#[test]
fn a_broken_patrol_takes_its_towns_at_the_set_up() {
    let paths = campaign_paths();
    let Some(data) = data().filter(|_| !paths.is_empty()) else {
        eprintln!("no game/campaigns or game/data; skipping");
        return;
    };
    let mut tried = 0u32;
    for path in &paths {
        let file = fs::read(path).unwrap();
        let (body, _) = unpacked(&file, scenario::ChunkKind::Players);
        let body: &'static [u8] = body.leak();
        let read = scenario::players_fields::read(body).unwrap();
        let Some(person) = read.players.iter().nth(1).filter(|p| p.computer.is_none()) else {
            continue;
        };
        let ids: Vec<u32> = person
            .player
            .roster
            .buckets
            .iter()
            .flat_map(|b| b.iter())
            .filter(|u| u.complex_unit.is_some_and(|c| c.goal_queues.count() > 0))
            .map(|u| u.rts.unit_id)
            .collect();
        for id in ids.into_iter().take(40) {
            let Some(patched) = with_broken_patrol(body, 1, id) else { continue };
            let changed = with_players(&file, &patched);
            tried += 1;
            let given = with_world(&data, &changed, &mut |world, loaded| {
                let restored = loaded.restored;
                assert_eq!(restored.unresolved_patrols, 1, "{}: the unit listed", path.display());
                if restored.town_patrols == 0 {
                    return false;
                }
                let unit = world.unit(id).unwrap();
                // A class without the Patrol button walks to the point instead
                // (`DispatchGoal`'s 0x1f4d, `notes/movement.md` 4.1.11): a later unit is tried.
                let game::behavior::Target::Patrol { group, .. } = unit.goal.target else {
                    let walks = matches!(unit.goal.target, game::behavior::Target::Location { .. });
                    assert!(walks, "{}: {id:#x} patrols or walks", path.display());
                    return false;
                };
                assert!(world.patrol_group(group).unwrap().town, "its town's group");
                (0..rts_engine::time::TICKS_PER_SECOND).for_each(|_| world.step());
                assert!(world.unit(id).is_some(), "it plays on");
                true
            });
            if given {
                eprintln!("{}: unit {id:#x} took its town's patrol, {tried} tried", path.display());
                return;
            }
        }
    }
    panic!("no person's unit stood in a town with a patrol group ({tried} tried)");
}

/// A new blank scenario (`scenario::blank`, 96 by 96 tiles of terrain 3) loads: its map into
/// the engine with every tile, its players into a world with no units, and the world runs a
/// second.
#[test]
fn a_new_map_loads() {
    let Some(data) = data() else {
        eprintln!("no game/data; skipping");
        return;
    };
    let side = 96;
    let mut scratch = vec![0u8; scenario::blank::scratch_bytes(side, side).unwrap() as usize];
    let mut file = vec![0u8; scratch.len() * 2];
    let length =
        scenario::blank::scenario(b"New", ((side, side), 3, 1), &|_, _| 0, &mut scratch, &mut file)
            .unwrap();
    file.truncate(length as usize);
    let (map_chunk, _) = unpacked(&file, scenario::ChunkKind::Map);
    let (players_chunk, _) = unpacked(&file, scenario::ChunkKind::Players);
    let source = scenario::map::Map::parse(&map_chunk).unwrap();
    let players = u32::try_from(PLAYER_COUNT_MAX).unwrap();
    let (tiles, vertices, visibility) = counts(side * 2, players);
    let (mut tile_storage, mut heights, mut counters) = (
        vec![Tile::default(); tiles as usize],
        vec![0.0; vertices as usize],
        vec![0; visibility as usize],
    );
    let storage =
        Storage { tiles: &mut tile_storage, heights: &mut heights, visibility: &mut counters };
    let map = Map::load(&source, &data.terrain_classes, players, storage).unwrap();
    let grid = (side * side * 4) as usize;
    let (mut stamp, mut cost, mut parent, mut state) =
        (vec![0; grid], vec![0; grid], vec![0; grid], vec![0; grid]);
    let (mut heap, mut parked) =
        (vec![(0, 0, 0); 1 << 16], vec![rts_engine::path::Parked::default(); 1 << 16]);
    let path = rts_engine::path::Storage {
        stamp: &mut stamp,
        cost: &mut cost,
        parent: &mut parent,
        state: &mut state,
        heap: &mut heap,
        parked: &mut parked,
    };
    let mut unit_tables = UnitTables::new();
    let rules = Rules {
        classes: &data.classes,
        combat: &data.tables,
        techs: &data.techs,
        catalog: game::effects::Catalog::empty(),
    };
    let mut stats = vec![Class::default(); PLAYER_COUNT_MAX * data.classes.len()];
    let tables = unit_tables.storage();
    let mut world =
        World::new(1, u8::try_from(players).unwrap(), map, rules, tables, &mut stats, path);
    world.set_turrets(&data.turrets);
    let loaded = game::original::load(&mut world, &players_chunk, None, None).unwrap();
    assert_eq!((loaded.placed, loaded.held, loaded.refused), (0, 0, 0));
    for _ in 0..rts_engine::time::TICKS_PER_SECOND {
        world.step();
    }
    assert_eq!(world.tick(), rts_engine::time::TICKS_PER_SECOND);
    assert!(world.units().is_empty(), "a blank map has no units");
}

/// A world's unit table at full size, its hot records and its grid's chain heads.
/// The unit table a world borrows, with its hot records, grid heads and contact pool.
struct UnitTables {
    units: Vec<Unit>,
    hot: Vec<game::lookup::Hot>,
    cells: Vec<u32>,
    contacts: Vec<game::contacts::Node>,
    sub_sectors: Vec<game::subsectors::SubSector>,
    route_nodes: Vec<game::routes::Node>,
    tables: Box<game::world_tables::Tables>,
    path_tables: Box<game::world_tables::PathTables>,
    group_tables: Box<game::world_tables::GroupTables>,
    tasks: Vec<game::world_tables::Task>,
    marks: Vec<game::units::OlderMark>,
    tried: Vec<u32>,
}

impl UnitTables {
    fn new() -> UnitTables {
        let units = vec![Unit::default(); UNITS_AT_FIRST as usize];
        let hot = vec![game::lookup::Hot::default(); units.len()];
        let contacts = vec![game::contacts::Node::default(); game::contacts::nodes(units.len())];
        UnitTables {
            units,
            hot,
            cells: vec![0; game::lookup::CHAIN_COUNT],
            contacts,
            sub_sectors: vec![
                game::subsectors::SubSector::default();
                game::subsectors::SUB_SECTORS_MAX
            ],
            route_nodes: vec![game::routes::Node::default(); game::routes::POOL_NODES],
            tables: Box::default(),
            path_tables: Box::default(),
            group_tables: Box::default(),
            tasks: vec![game::world_tables::Task::default(); game::world_tables::TASKS_MAX],
            marks: vec![game::units::OlderMark::default(); game::units::OLDER_MARKS_MAX],
            tried: vec![0; game::units::TRIED_WORDS],
        }
    }

    fn storage(&mut self) -> game::units::Storage<'_> {
        game::units::Storage {
            units: &mut self.units,
            more: None,
            hot: &mut self.hot,
            cells: &mut self.cells,
            contacts: &mut self.contacts,
            sub_sectors: &mut self.sub_sectors,
            route_nodes: &mut self.route_nodes,
            tables: &mut self.tables,
            path_tables: &mut self.path_tables,
            group_tables: &mut self.group_tables,
            tasks: &mut self.tasks,
            marks: &mut self.marks,
            tried: &mut self.tried,
        }
    }
}

/// Each campaign scenario's players keep the statistics the file holds
/// (`EEPlayerStatistics::Restore` 0055de34): the load records nothing (`DAT_00918e98`), so
/// every listed row's latest value is its last pair's and its highest the file's word (or the
/// last pair's when above), and no loaded unit, epoch or tech adds to them; the scenario
/// variables are the file's too.
#[test]
fn every_campaign_keeps_its_statistics() {
    let paths = campaign_paths();
    let Some(data) = data().filter(|_| !paths.is_empty()) else {
        eprintln!("no game/campaigns or game/data; skipping");
        return;
    };
    let mut rows_checked = 0u32;
    for path in &paths {
        let saved = as_saved_game(&fs::read(path).unwrap(), 90_000.0);
        let (players_chunk, _) = unpacked(&saved, scenario::ChunkKind::Players);
        let chunk = scenario::players_fields::read(&players_chunk).unwrap();
        with_world(&data, &saved, &mut |world, _| {
            for (slot, player) in (0u8..).zip(chunk.players.iter()) {
                let Some(state) = world.player(slot) else { continue };
                let statistics = state.statistics;
                for (id, row) in (0u8..).zip(player.player.statistics.rows.iter()) {
                    let last = row.pairs.iter().last().map_or(0, |pair| pair[0]);
                    let at = usize::from(id);
                    assert_eq!(statistics.last[at], last, "{} row {id}", path.display());
                    assert_eq!(statistics.highest[at], row.word.max(last), "{}", path.display());
                    rows_checked += 1;
                }
                for (variable, word) in (0u32..).zip(player.player.words_a44) {
                    let value = i32::from_ne_bytes(word.to_ne_bytes());
                    assert_eq!(world.variable(slot, variable), value, "{}", path.display());
                }
            }
        });
    }
    eprintln!("{} campaign files: {rows_checked} statistics rows as saved", paths.len());
}

/// Every gate in the campaigns (each rewritten as a game saved ninety seconds in) and in the
/// user's original saves loads as the original keeps it (`game::chains`): five units of a gate
/// class, one owner, chained from the middle part, which has no unit before it, through the
/// doors to the posts (`EEUCGate::GetPart` finds each), the head and doors in one gate action
/// (Closed unless their records name another) and the posts Idle, or all five dying as their
/// records say; and every world then plays two seconds.
fn every_gate_loads_as_a_chain_of_five(part: usize) {
    assert!(part < PARTS, "part {part} of {PARTS}");
    let mut files: Vec<(String, Vec<u8>)> = campaign_paths()
        .iter()
        .map(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            (name, as_saved_game(&fs::read(p).unwrap(), 90_000.0))
        })
        .collect();
    let mut saves: Vec<PathBuf> = fs::read_dir(root().join("saves/original"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| fs::read(p).is_ok_and(|bytes| original_saved_game(&bytes)))
        .collect();
    saves.sort();
    for (index, path) in saves.iter().enumerate() {
        files.push((format!("save {index}"), fs::read(path).unwrap()));
    }
    let Some(data) = data().filter(|_| !files.is_empty()) else {
        eprintln!("no game/campaigns, saves or data; skipping");
        return;
    };
    let mut heads = 0u32;
    for (name, file) in files.iter().skip(part).step_by(PARTS) {
        heads += with_world(&data, file, &mut |world, _| {
            let found = gate_heads(world, &data, name);
            for _ in 0..2 * rts_engine::time::TICKS_PER_SECOND {
                world.step();
            }
            found
        });
    }
    eprintln!("{} files: {heads} gates", files.len());
    assert!(heads > 0, "the campaigns hold gates");
}

in_parts! { every_gate_loads_as_a_chain_of_five:
    every_gate_loads_as_a_chain_of_five_0 0
    every_gate_loads_as_a_chain_of_five_1 1
    every_gate_loads_as_a_chain_of_five_2 2
    every_gate_loads_as_a_chain_of_five_3 3
    every_gate_loads_as_a_chain_of_five_4 4
    every_gate_loads_as_a_chain_of_five_5 5
    every_gate_loads_as_a_chain_of_five_6 6
    every_gate_loads_as_a_chain_of_five_7 7
}

/// Checks every gate head in `world` (see [`every_gate_loads_as_a_chain_of_five`]); returns how
/// many there are.
fn gate_heads(world: &World<'_>, data: &Data, name: &str) -> u32 {
    const GATE: i32 = 25;
    let gate = |unit: &Unit| data.classes[usize::from(unit.class)].unit_class == GATE;
    let mut heads = 0u32;
    for (index, unit) in world.units().iter().enumerate() {
        let index = u32::try_from(index).unwrap();
        if !unit.alive || !gate(unit) || unit.container != 0 || unit.next == 0 {
            continue;
        }
        heads += 1;
        let parts: Vec<Unit> = (0..5)
            .map(|p| world.gate_part(index, p).unwrap_or_else(|| panic!("{name}: part {p}")))
            .map(|at| world.units()[at as usize])
            .collect();
        assert!(parts.iter().all(|p| gate(p) && p.owner == unit.owner), "{name}: {parts:?}");
        let ids: std::collections::BTreeSet<u32> = parts.iter().map(|p| p.id).collect();
        assert_eq!(ids.len(), 5, "{name}: five parts");
        assert_eq!(parts[2].id, unit.id, "{name}: the head is the middle");
        let actions: Vec<u16> = parts.iter().map(|p| p.action).collect();
        // Every part takes the action its record gives (`game::restore`): the head and doors
        // one of the gate's four (Closed when a record names none) and the posts Idle, or the
        // whole gate in one of Generic Death's, which the gate script includes (save 15 holds
        // a gate dying, all five parts in Dying).
        let doors = [actions[1], actions[2], actions[3]];
        assert!(doors.iter().all(|a| *a == doors[0]), "{name}: {:#x} {actions:?}", unit.id);
        if (6000..=6003).contains(&doors[0]) {
            assert!(actions.iter().all(|a| *a == doors[0]), "{name}: {:#x} {actions:?}", unit.id);
        } else {
            assert!((15000..=15003).contains(&doors[0]), "{name}: {:#x} {actions:?}", unit.id);
            assert_eq!((actions[0], actions[4]), (5000, 5000), "{name}: {:#x}", unit.id);
        }
    }
    heads
}

/// Every campaign scenario, each as a saved game ninety seconds in, and every original saved
/// game in the user's data: once loaded, each living complex unit holds what its record says
/// before the set-up's orders, for every field `game::restore` puts back (`EEComplexUnit::Restore` 005e191d), compared
/// field by field with the file (`game::restore::mismatches`); and the world saved in the port's
/// own format and loaded into a fresh world on the same file still matches the file.
fn every_file_restores_its_units_field_by_field(part: usize) {
    assert!(part < PARTS, "part {part} of {PARTS}");
    let mut paths: Vec<(PathBuf, bool)> =
        campaign_paths().into_iter().map(|p| (p, false)).collect();
    let saves = fs::read_dir(root().join("saves/original")).into_iter().flatten().flatten();
    let mut originals: Vec<PathBuf> = saves.map(|e| e.path()).collect();
    originals.retain(|path| fs::read(path).is_ok_and(|bytes| original_saved_game(&bytes)));
    originals.sort();
    paths.extend(originals.into_iter().map(|p| (p, true)));
    let Some(data) = data().filter(|_| !paths.is_empty()) else {
        eprintln!("no game/campaigns or game/data; skipping");
        return;
    };
    let mut totals = game::restore::Restored::default();
    let (mut compared, mut most_held) = (0u32, 0u32);
    for (index, (path, original)) in paths.iter().enumerate().skip(part).step_by(PARTS) {
        let read = fs::read(path).unwrap();
        let files = if *original { vec![read] } else { vec![as_saved_game(&read, 90_000.0), read] };
        for (at, file) in files.iter().enumerate() {
            let (players, _) = unpacked(file, scenario::ChunkKind::Players);
            let shown =
                if *original { format!("save {index}") } else { path.display().to_string() };
            let name = if at == 0 && !*original { format!("{shown} saved at 90 s") } else { shown };
            let saved = with_world_loaded(&data, file, (true, true), &mut |world, loaded| {
                let found = game::restore::mismatches(world, &players).unwrap();
                let first = world.unit(found.first);
                assert_eq!(found.total(), 0, "{name}: {found:?} {first:?}");
                compared += found.compared;
                let r = loaded.restored;
                totals.units += r.units;
                totals.queued += r.queued;
                totals.queued_dropped += r.queued_dropped;
                totals.unheaded += r.unheaded;
                totals.rallies += r.rallies;
                totals.sorties += r.sorties;
                most_held = most_held.max(world.goals_held());
                totals.heads += r.heads;
                totals.failed += r.failed;
                totals.paths += r.paths;
                totals.groups += r.groups;
                totals.longest = totals.longest.max(r.longest);
                for (total, count) in totals.dropped_by_type.iter_mut().zip(r.dropped_by_type) {
                    *total += count;
                }
                let mut bytes = vec![0u8; 1 << 25];
                let length = game::save::save(world, &mut bytes).unwrap();
                bytes.truncate(length as usize);
                bytes
            });
            with_world_loaded(&data, file, (true, true), &mut |fresh, _| {
                game::save::load(fresh, &saved).unwrap();
                let found = game::restore::mismatches(fresh, &players).unwrap();
                assert_eq!(
                    found.total(),
                    0,
                    "{name}, saved and loaded again: {found:?} {:?}",
                    fresh.unit(found.first)
                );
            });
        }
    }
    eprintln!(
        "{} files: {compared} complex units compared field by field, at most {most_held} goals \
         queued in one; {totals:?}",
        paths.len()
    );
    assert!(compared > 0, "units compared");
    // Every goal type comes back: a scripted transport keeps its own load and its unloads.
    let dropped: u32 = totals.dropped_by_type.iter().sum();
    assert_eq!(dropped, 0, "every goal type comes back: {:?}", totals.dropped_by_type);
}

in_parts! { every_file_restores_its_units_field_by_field:
    every_file_restores_its_units_field_by_field_0 0
    every_file_restores_its_units_field_by_field_1 1
    every_file_restores_its_units_field_by_field_2 2
    every_file_restores_its_units_field_by_field_3 3
    every_file_restores_its_units_field_by_field_4 4
    every_file_restores_its_units_field_by_field_5 5
    every_file_restores_its_units_field_by_field_6 6
    every_file_restores_its_units_field_by_field_7 7
}

/// Every original saved game in the user's data (`game/saves/original`, named by index only):
/// the checksum chunk's word is `World::saved_game_checksum` (`game::saved_checksum`,
/// `notes/players.md` 16) of the loaded world with the file's player names and the generic
/// chunk's map seed, once each player's unit count (`+0x460`) and population (`+0xb10`) are
/// taken from the file rather than the port's: the original recounts the population only at a
/// player's update, and the port does not list every unit the file does (path points), so
/// those two may differ from the loaded world. Then every save agrees to the word: the rest of
/// each player's tree, its next serial among it, is the file's (`RTSPlayer::Load` 0055fc01).
/// Campaign scenarios are not compared: the load sets their trees up for the start.
/// Each player's tally (`+0xb0c`) is `World::gained_tally` of the loaded world.
#[test]
fn every_saved_game_keeps_the_checksum_of_its_players() {
    let saves = fs::read_dir(root().join("saves/original")).into_iter().flatten().flatten();
    let mut paths: Vec<PathBuf> = saves.map(|e| e.path()).collect();
    paths.retain(|path| fs::read(path).is_ok_and(|bytes| original_saved_game(&bytes)));
    paths.sort();
    let Some(data) = data().filter(|_| !paths.is_empty()) else {
        eprintln!("no original saved games under game/saves/original; skipping");
        return;
    };
    let (mut exact, mut zero, mut small, mut other) = (0u32, 0u32, 0u32, 0u32);
    let (mut tallies, mut tallies_off) = (0u32, 0u32);
    for (index, path) in paths.iter().enumerate() {
        let file = fs::read(path).unwrap();
        let (checksums, _) = unpacked(&file, scenario::ChunkKind::Checksum);
        let checksums = scenario::small::read_checksums(&checksums).unwrap();
        let stored: Vec<u32> = checksums.entries().map(|(_, word)| word).collect();
        assert_eq!(stored.len(), 1, "save {index}: one entry out of verbose mode");
        let (generic, _) = unpacked(&file, scenario::ChunkKind::Generic);
        let seed = scenario::small::read_generic(&generic).unwrap();
        let (players_chunk, _) = unpacked(&file, scenario::ChunkKind::Players);
        let fields = scenario::players_fields::read(&players_chunk).unwrap();
        let names: Vec<Option<&[u8]>> =
            fields.players.iter().map(|p| Some(p.player.roster.name)).collect();
        // The original summed the file before any load could strand a unit (0043d8ed).
        let (port, from_file) =
            with_world_loaded(&data, &file, (false, in_play(&file)), &mut |world, _| {
                let mut from_file = world.saved_game_checksum(&names, seed);
                for (slot, player) in (0u8..).zip(fields.players.iter()) {
                    let body = player.player;
                    from_file = from_file
                        .wrapping_sub(world.player_unit_count(slot))
                        .wrapping_add_signed(world.population_added(slot).wrapping_neg())
                        .wrapping_add(body.roster.unit_count)
                        .wrapping_add(body.words_b10[0]);
                    // The start's points take serials in the original's first tick, after its sum;
                    // the port numbers a tick-0 file's as it loads.
                    let points = world.town_points().iter().filter(|p| p.owner == slot).count();
                    if world.tick() == 0 {
                        from_file = from_file.wrapping_sub(u32::try_from(points).unwrap());
                    }
                    tallies += 1;
                    if world.gained_tally(slot) != body.word_b0c {
                        eprintln!(
                            "save {index}: player {slot}'s tally {}",
                            world.gained_tally(slot)
                        );
                        tallies_off += 1;
                    }
                }
                (world.saved_game_checksum(&names, seed), from_file)
            });
        let left = i32::from_ne_bytes(stored[0].wrapping_sub(from_file).to_ne_bytes());
        eprintln!("save {index}: left {left}, the port's own sum {}", port == stored[0]);
        exact += u32::from(port == stored[0]);
        match left {
            0 => zero += 1,
            1..=32 => small += 1,
            _ => other += 1,
        }
    }
    eprintln!(
        "{} saves: {exact} exact, {zero} exact with the file's two counters, {small} a few \
         units off, {other} otherwise",
        paths.len()
    );
    assert!(exact > 0, "some saves agree with the port's own counts");
    assert_eq!(zero, u32::try_from(paths.len()).unwrap(), "every save agrees to the word");
    assert_eq!(small + other, 0, "none off");
    eprintln!("{tallies} players' tallies, {tallies_off} off");
    assert!(tallies > 0, "players compared");
    assert!(tallies_off <= 1, "the frozen game's player out of the game aside");
}
/// The ticks compared after a save, and those played before one in the middle of play.
const CARRIED_TICKS: u32 = 300;
const PLAYED_TICKS: u32 = 120;

/// A unit's fields as their `Debug` lines, by name.
fn fields_of(unit: &Unit) -> std::collections::BTreeMap<String, String> {
    let mut fields = std::collections::BTreeMap::<String, String>::new();
    let mut name = String::new();
    for line in format!("{unit:#?}").lines() {
        if line.starts_with("    ") && line.as_bytes()[4].is_ascii_lowercase() {
            name = line.trim().split(':').next().unwrap().to_string();
        }
        fields.entry(name.clone()).or_default().push_str(line.trim());
    }
    fields
}

/// The heading a flier's next step starts from, as [`fields_of`] prints it: the kept one, or
/// its own.
fn heading(fields: &std::collections::BTreeMap<String, String>) -> String {
    let field = Some(&fields["kept_yaw"]).filter(|kept| *kept != "kept_yaw: None,");
    let field = field.unwrap_or(&fields["yaw"]);
    let number = |c: &char| c.is_ascii_digit() || "-.e".contains(*c);
    let value = field.split(": ").nth(1).expect("a value");
    value.trim_start_matches("Some(").chars().take_while(number).collect()
}

/// The fields a saved game of the original has no room for, or that the world rebuilds: the
/// places in its indexes, what a walk around a blocker remembers, the pushes between units, and
/// what lies behind a unit on its path.
const UNSAVED: [&str; 33] = [
    "activation",
    "ahead",
    "animation_held",
    "approach",
    "avoid",
    "behind",
    "beyond_place",
    "blocked_before_ms",
    "cell",
    "exact",
    "id_next",
    "lead_height",
    "length_beyond",
    "list_next",
    "list_previous",
    "listed",
    "push",
    "queue_at",
    // Its goals are compared as "goal queue"; where they lie in the pool is no rule's.
    "queued",
    "regioned",
    "seen_hit_points",
    "sidesteps",
    "snapped",
    "snapped_near",
    "unreachable",
    "waypoint_base",
    "waypoint_count",
    "waypoint_heights",
    "waypoint_lengths",
    "waypoint_next",
    "waypoint_points",
    "waypoints",
    "waypoints_beyond",
];

/// A unit's fields the original's record keeps, its goals without their path attempts
/// (`EEUnitGoal+0x18`, which `EEUnitGoal::Save` leaves out).
fn kept_fields(unit: &Unit) -> std::collections::BTreeMap<String, String> {
    let mut fields = fields_of(unit);
    fields.retain(|name, _| !UNSAVED.contains(&name.as_str()));
    for value in fields.values_mut() {
        while let Some(at) = value.find("attempts: ") {
            let end = value[at..].find(',').map_or(value.len(), |e| at + e + 1);
            value.replace_range(at..end, "");
        }
    }
    fields
}

/// Whether field `name`, `value` as it was saved, came back as `back` for having been written as
/// a share of its class's most, a quotient cut short as it is read: one less, as NeoEE loses it
/// too (`save_record`'s ratio). Only the four counts the record keeps so.
fn cut_short(name: &str, value: &str, back: &str) -> bool {
    let shares = ["flight_milliseconds", "garrison", "mana", "hit_points"];
    let count = |text: &str| -> Option<u32> {
        text.strip_prefix(name)?.strip_prefix(": ")?.trim_end_matches(',').parse().ok()
    };
    let (Some(value), Some(back)) = (count(value), count(back)) else { return false };
    shares.contains(&name) && value == back + 1
}

/// Each of the user's original saved games loaded, written at once as the original's saved
/// game (`save_original`) and loaded into a fresh world, which then plays [`CARRIED_TICKS`]
/// with the checksum and the generator of the world that was never saved. The original's record
/// has no room for a goal's path attempts (`+0x18`), which a loaded game's first searches
/// already count: a game with one may part, and is told. Nor has it a projectile's target that
/// has no hit points left, which the load's strandings kill (`EEUGAttackUnit::Save` 0060b4b6
/// writes -1, and a projectile whose goal names no unit hangs in the air from the load on,
/// `notes/saved-games-format.md` 6): a game with one may part too.
fn every_saved_game_goes_on_after_a_save(part: usize) {
    assert!(part < PARTS, "part {part} of {PARTS}");
    let Some(data) = data() else { return };
    let paths = original_saves();
    let counters = game::parity::OriginalCounters::default();
    // The generator after every tick, the whole checksum (the dear one) after the first ten and
    // then every tenth.
    let state = |world: &World<'_>, tick: u32| {
        let sum = (tick < 10 || tick % 10 == 9).then(|| world.original_checksum(counters));
        (sum, world.random_state())
    };
    for (at, path) in paths.iter().enumerate().skip(part).step_by(PARTS) {
        let file = fs::read(path).unwrap();
        let mut sums = Vec::new();
        let (mut tried, mut lost) = (0, 0);
        let written = with_world(&data, &file, &mut |world, _| {
            let (written, _) = save_original(world, &file);
            game::save::rebuild_derived(world);
            tried = world.units().iter().filter(|u| u.goal.attempts > 0).count();
            lost = lost_targets(world);
            for tick in 0..CARRIED_TICKS {
                world.step();
                sums.push(state(world, tick));
            }
            written
        });
        with_world(&data, &written, &mut |world, _| {
            let parted = (0..CARRIED_TICKS).zip(&sums).position(|(tick, sum)| {
                world.step();
                state(world, tick) != *sum
            });
            let excused = tried > 0 || lost > 0;
            assert!(parted.is_none() || excused, "save {at} parts at tick {parted:?}");
            if let Some(tick) = parted {
                eprintln!(
                    "save {at} parts at tick {tick}, with {tried} goals already tried and \
                     {lost} projectiles aimed at units with no hit points"
                );
            }
        });
    }
}

/// The projectiles in the air whose target has no hit points left, which a save names as -1.
fn lost_targets(world: &World<'_>) -> usize {
    let lost = |shot: &&game::shots::Shot| {
        shot.target != game::shots::GROUND
            && world.unit(shot.target).is_none_or(|unit| unit.hit_points < 1)
    };
    world.shots().iter().filter(lost).count()
}

in_parts! { every_saved_game_goes_on_after_a_save:
    every_saved_game_goes_on_after_a_save_0 0
    every_saved_game_goes_on_after_a_save_1 1
    every_saved_game_goes_on_after_a_save_2 2
    every_saved_game_goes_on_after_a_save_3 3
    every_saved_game_goes_on_after_a_save_4 4
    every_saved_game_goes_on_after_a_save_5 5
    every_saved_game_goes_on_after_a_save_6 6
    every_saved_game_goes_on_after_a_save_7 7
}

/// Each of the user's original saved games played [`PLAYED_TICKS`], the port's own projectiles
/// in the air, and written as the original's saved game (`save_original`); that file loaded,
/// written again at once and loaded once more plays [`CARRIED_TICKS`] with the checksum and the
/// generator of the world it was written from. The original's load starts every projectile's
/// flight again (`notes/saved-games-format.md` 6), so a game loaded mid-flight goes on as its
/// first load did, not as unbroken play; the goals' path attempts and the projectiles aimed at
/// units with no hit points part as in [`every_saved_game_goes_on_after_a_save`].
fn every_game_in_play_goes_on_after_two_saves(part: usize) {
    assert!(part < PARTS, "part {part} of {PARTS}");
    let Some(data) = data() else { return };
    let paths = original_saves();
    let counters = game::parity::OriginalCounters::default();
    let state = |world: &World<'_>, tick: u32| {
        let sum = (tick < 10 || tick % 10 == 9).then(|| world.original_checksum(counters));
        (sum, world.random_state())
    };
    let mut flying = 0usize;
    for (at, path) in paths.iter().enumerate().skip(part).step_by(PARTS) {
        let file = fs::read(path).unwrap();
        let first = with_world(&data, &file, &mut |world, _| {
            (0..PLAYED_TICKS).for_each(|_| world.step());
            flying += world.shots().len() + world.remains().len();
            save_original(world, &file).0
        });
        let mut sums = Vec::new();
        let (mut tried, mut lost) = (0, 0);
        let second = with_world(&data, &first, &mut |world, _| {
            let (written, _) = save_original(world, &first);
            game::save::rebuild_derived(world);
            tried = world.units().iter().filter(|u| u.goal.attempts > 0).count();
            lost = lost_targets(world);
            for tick in 0..CARRIED_TICKS {
                world.step();
                sums.push(state(world, tick));
            }
            written
        });
        with_world(&data, &second, &mut |world, _| {
            let parted = (0..CARRIED_TICKS).zip(&sums).position(|(tick, sum)| {
                world.step();
                state(world, tick) != *sum
            });
            let excused = tried > 0 || lost > 0;
            assert!(parted.is_none() || excused, "save {at} parts at tick {parted:?}");
            if let Some(tick) = parted {
                eprintln!("save {at} parts at tick {tick}, {tried} goals tried, {lost} lost");
            }
        });
    }
    eprintln!("{flying} projectiles in the air or lying when the games were saved");
}

in_parts! { every_game_in_play_goes_on_after_two_saves:
    every_game_in_play_goes_on_after_two_saves_0 0
    every_game_in_play_goes_on_after_two_saves_1 1
    every_game_in_play_goes_on_after_two_saves_2 2
    every_game_in_play_goes_on_after_two_saves_3 3
    every_game_in_play_goes_on_after_two_saves_4 4
    every_game_in_play_goes_on_after_two_saves_5 5
    every_game_in_play_goes_on_after_two_saves_6 6
    every_game_in_play_goes_on_after_two_saves_7 7
}

/// The ticks [`every_saved_game_s_computer_players_go_on`] plays: a minute.
const COMPUTER_TICKS: u32 = 1200;

/// Each of the user's original saved games loads its computer players' managers from their
/// records (`game::computer::loaded`): every computer record of a player in the game is taken,
/// and the computer players, made for the file's computer slots but player 1's, play on from
/// that state for a minute, twice alike, without a panic.
fn every_saved_game_s_computer_players_go_on(part: usize) {
    assert!(part < PARTS, "part {part} of {PARTS}");
    let Some(data) = data() else { return };
    let paths = original_saves();
    let difficulty = game::computer::Difficulty::Hard;
    let (mut computers, mut records, mut groups) = (0u32, 0u32, [0u32; 14]);
    for (at, path) in paths.iter().enumerate().skip(part).step_by(PARTS) {
        let file = fs::read(path).unwrap();
        let (players_chunk, _) = unpacked(&file, scenario::ChunkKind::Players);
        let chunk = scenario::players_fields::read(&players_chunk).unwrap();
        let play = || {
            with_world(&data, &file, &mut |world, loaded| {
                let mask = world.computer_slots() & !0b10;
                let mut players = game::computer::Computers::new(
                    world,
                    mask,
                    &data.attributes,
                    data.roster,
                    difficulty,
                );
                for _ in 0..COMPUTER_TICKS {
                    world.step_with(&mut |w| players.step(w));
                }
                (loaded.computers, loaded.groups, players.hash(world.checksum()))
            })
        };
        let (taken, placed, sum) = play();
        assert_eq!(play(), (taken, placed, sum), "save {at}: two plays alike");
        eprintln!("save {at}: groups, sub-groups placed and dropped {placed:?}");
        for (total, count) in groups.iter_mut().zip(placed) {
            *total += count;
        }
        let in_game = chunk.players.iter().skip(1).take(PLAYER_COUNT_MAX - 1);
        let held = in_game.filter(|p| p.computer.is_some()).count();
        assert_eq!(taken as usize, held, "save {at}: every computer record taken");
        (computers, records) = (computers + taken, records + u32::try_from(held).unwrap());
    }
    eprintln!("{computers} computer players of {records} records loaded and played on");
    eprintln!("groups, sub-groups placed and dropped: {groups:?}");
}

in_parts! { every_saved_game_s_computer_players_go_on:
    every_saved_game_s_computer_players_go_on_0 0
    every_saved_game_s_computer_players_go_on_1 1
    every_saved_game_s_computer_players_go_on_2 2
    every_saved_game_s_computer_players_go_on_3 3
    every_saved_game_s_computer_players_go_on_4 4
    every_saved_game_s_computer_players_go_on_5 5
    every_saved_game_s_computer_players_go_on_6 6
    every_saved_game_s_computer_players_go_on_7 7
}

/// What a unit on the map carries through a saved game made in the middle of play, whatever
/// became of the units its goals and its attacker name.
const CARRIED: [&str; 39] = [
    "ammunition",
    "animation",
    "build_count",
    "builds",
    "class",
    "cloaked",
    "conversion_start",
    "crowding",
    "exit_angle",
    "ferry",
    "flight_milliseconds",
    "frame",
    "frame_milliseconds",
    "frozen",
    "garrison",
    "garrison_into",
    "gate_open",
    "heal_search",
    "heartened",
    "kills",
    "lane",
    "launch",
    "locked",
    "mana",
    "marks",
    "opacity",
    "owner",
    "production_milliseconds",
    "queue_length",
    "regeneration_milliseconds",
    "reload_milliseconds",
    "scan_milliseconds",
    "shaken",
    "speed",
    "stance",
    "turret_angles",
    "x",
    "y",
    "yaw",
];

/// How many attack goals of the saved game `file` aim at each unit, by its id.
fn attack_goals_aimed(file: &[u8]) -> std::collections::BTreeMap<u32, u32> {
    let (players, _) = unpacked(file, scenario::ChunkKind::Players);
    let read = scenario::players_fields::read(&players).unwrap();
    let mut aimed = std::collections::BTreeMap::new();
    for player in read.players.iter() {
        let units = player.player.roster.buckets.iter().flat_map(|bucket| bucket.iter());
        for unit in units.filter_map(|unit| unit.complex_unit) {
            for goal in unit.goal_queues.iter().flat_map(|queue| queue.goals.iter()) {
                if let scenario::players_fields::GoalFields::AttackUnit { target, .. } = goal.fields
                {
                    *aimed.entry(target).or_insert(0) += 1;
                }
            }
        }
    }
    aimed
}

/// Each of the user's original saved games played [`PLAYED_TICKS`] and written as the
/// original's: every scripted unit on the map comes back with the fields [`CARRIED`] names.
fn every_game_in_play_keeps_its_units(part: usize) {
    assert!(part < PARTS, "part {part} of {PARTS}");
    let Some(data) = data() else { return };
    let paths = original_saves();
    for (at, path) in paths.iter().enumerate().skip(part).step_by(PARTS) {
        let file = fs::read(path).unwrap();
        let mut units: Vec<Unit> = Vec::new();
        let (written, saved) = with_world(&data, &file, &mut |world, _| {
            (0..PLAYED_TICKS).for_each(|_| world.step());
            units.extend(world.units().iter().filter(|u| u.alive && !u.held && u.action != 0));
            save_original(world, &file)
        });
        let aimed = attack_goals_aimed(&written);
        with_world(&data, &written, &mut |world, _| {
            let mut unwritten = 0;
            for unit in &units {
                let Some(back) = world.unit(unit.id) else {
                    unwritten += 1;
                    continue;
                };
                let (kept, back) = (fields_of(unit), fields_of(back));
                for name in CARRIED {
                    // A flier shown apart from its kept heading is shown as its transformation
                    // gives it, within what the tables' sine and cosine lose.
                    if name == "yaw" && kept["kept_yaw"] != "kept_yaw: None," {
                        let shown = world.unit(unit.id).expect("held above").yaw;
                        assert!((shown - unit.yaw).abs() < 2.0e-4, "save {at}: {unit:?}");
                        // One that shows just what its kept heading makes has the same record
                        // as one turned to it, and loads as that: the next step starts alike.
                        assert_eq!(heading(&kept), heading(&back), "save {at}: {unit:?}");
                        continue;
                    }
                    if cut_short(name, &kept[name], &back[name]) {
                        continue;
                    }
                    // A queue the load empties, for a goal whose unit is gone, no longer
                    // counts on the units its attack goals aimed at (0060aee3).
                    if name == "crowding" {
                        let count = |text: &str| -> u32 {
                            let digits = text.trim_start_matches("crowding: ");
                            digits.trim_end_matches(',').parse().expect("a count")
                        };
                        let (before, after) = (count(&kept[name]), count(&back[name]));
                        let most = aimed.get(&unit.id).copied().unwrap_or(0);
                        assert!(after <= before && before - after <= most, "save {at}: {unit:?}");
                        continue;
                    }
                    assert_eq!(kept[name], back[name], "save {at}: {name} of {unit:?}");
                }
            }
            assert!(unwritten <= saved.unwritten, "save {at}: {unwritten} units lost");
        });
    }
}

in_parts! { every_game_in_play_keeps_its_units:
    every_game_in_play_keeps_its_units_0 0
    every_game_in_play_keeps_its_units_1 1
    every_game_in_play_keeps_its_units_2 2
    every_game_in_play_keeps_its_units_3 3
    every_game_in_play_keeps_its_units_4 4
    every_game_in_play_keeps_its_units_5 5
    every_game_in_play_keeps_its_units_6 6
    every_game_in_play_keeps_its_units_7 7
}

/// The ticks between two saves of [`every_campaign_s_game_saves_whole`], and how many it makes.
const BETWEEN_SAVES: u32 = 1200;
const SAVES: u32 = 2;

/// What a player keeps through a saved game besides its units: its stockpile, epoch, counts
/// toward the next epochs, and the techs researched, obsolete and disabled. A disabled tech
/// researched all the same (a hero a scenario places) is not researched again by a load, the
/// original's either (`EETechTreeNode::MarkResearched` 005bf335).
fn player_kept(world: &World<'_>, player: u8) -> Vec<String> {
    let state = world.player(player).unwrap();
    let mut kept =
        vec![format!("{:?} {} {:?}", state.stockpile, state.epoch, state.epoch_progress)];
    for position in 0..u16::try_from(world.techs().len()).unwrap() {
        let states = world.tech_states(player, position);
        let id = world.techs()[usize::from(position)].id;
        for (name, held) in [
            ("researched", states.researched && !states.disabled),
            ("obsolete", states.obsolete),
            ("disabled", states.disabled),
        ] {
            if held {
                kept.push(format!("{name} {id}"));
            }
        }
    }
    kept
}

/// A unit's fields that a saved game made in play brings back: those [`kept_fields`] names, but
/// what the original has no place for (where its area effects stood at the last beat and whose, a
/// tilt a push left, its stamp in an airport's queue, a detour's clock, the object its next
/// waypoint was given up to, `+0x20c`, which `EEComplexUnit::Save` 005e6c29 leaves out), what names
/// a unit since gone, and what nothing reads as the unit is (a begun mark on a finished building,
/// the yaw of no contact, the clock of no goal, the route of another, a flier's attitude and goal
/// aboard). A body keeps its place and its class. The goal of a unit whose path search waits is
/// asked for again on loading, which may lead it there by waypoints.
fn resumed_fields(world: &World<'_>, unit: &Unit) -> std::collections::BTreeMap<String, String> {
    use game::behavior::{Point, Target};
    let mut unit = *unit;
    unit.begun &= unit.foundation;
    // Nothing reads the yaw and the height of a contact point forgotten.
    if unit.contact.is_none() {
        (unit.contact_yaw, unit.contact_height) = (0.0, 0.0);
    }
    if unit.goal.target == Target::None {
        unit.goal_stamp = 0;
    }
    if let Target::Location { x, y, point, .. } = &mut unit.goal.target {
        let centre = |v: u16| (f32::from(v) + 0.5).to_bits();
        if *point == (Point::Exact { x: centre(*x), y: centre(*y), z: 0 }) {
            *point = Point::Centre;
        }
    }
    let lives = |id: &u32| world.unit(*id).is_some_and(|u| !u.deleted);
    unit.attacker = unit.attacker.filter(lives);
    unit.last_gathered = unit.last_gathered.filter(lives);
    let (count, builds) = (usize::from(unit.build_count), unit.builds);
    unit.builds = [0; 8];
    unit.build_count = 0;
    for site in builds[..count].iter().filter(|id| lives(id)) {
        unit.builds[usize::from(unit.build_count)] = *site;
        unit.build_count += 1;
    }
    // `EEUGGather::Save` (00611268) writes neither once it is out of the world, and no mode
    // without the resource.
    if let Target::Gather { resource, storage, mode } = &mut unit.goal.target {
        *resource = resource.filter(lives);
        *storage = storage.filter(lives);
        if resource.is_none() {
            *mode = game::behavior::Mode::Storage;
        }
    }
    let mut fields = kept_fields(&unit);
    if world.path_goal(unit.id).is_some() {
        fields.retain(|name, _| !["goal", "goal_stamp"].contains(&name.as_str()));
    }
    // The fog images (`fog`) lie on the map's tiles in the file, not in the unit's record: the
    // app writes them there and `world_builder::scenario_game` takes them up, neither of which
    // this load goes through.
    let unsaved = [
        "area_point",
        "area_source",
        "blocker",
        "chain",
        "file_axes",
        "fog",
        "head_on_until",
        "held_tilt",
        "kept_yaw",
        "queued",
        "short_path",
        "yaw",
    ];
    fields.retain(|name, _| !unsaved.contains(&name.as_str()));
    // The file lists each control's airports in the order they joined it: the place in its
    // control comes back, the number, one count over every player, does not.
    if unit.registered != 0 {
        let control =
            |u: &Unit| (u.owner, world.class(u.class).map(|class| class.air_traffic_kind));
        let before = |u: &&Unit| {
            u.registered != 0 && u.registered < unit.registered && control(u) == control(&unit)
        };
        let place = world.units().iter().filter(before).count();
        fields.insert("registered".into(), format!("place {place} in its control"));
    }
    if unit.held {
        let aboard = ["attitude", "bank", "boarded", "goal", "z"];
        fields.retain(|name, _| !aboard.contains(&name.as_str()));
    }
    if !unit.alive {
        let body = ["class", "owner", "x", "y", "hit_points"];
        fields.retain(|name, _| body.contains(&name.as_str()));
    }
    fields
}

/// The units whose goal queue 0 in `file`, a saved game just written of `world`, holds a goal the
/// load cannot resolve, at its head or waiting (behind the waypoints to it, say): an attack whose
/// target had no hit points left, written -1 (`EEUGAttackUnit::Save` 0060b4b6), or a build on a
/// site since deleted, written by the id the site keeps (`EEUGBuildRepair::Save` 0060cd59) though
/// it left its player's list (`EEPlayer::DeleteQueuedUnits` 0055f947) and is not in the file. The
/// goal's `RepairPointers` (0060b3ee, 0060cc3a) fails, and `ResolveReferences` (005e6024) empties
/// the whole queue and puts the unit in Idle.
fn emptied_by_the_load(world: &World<'_>, file: &[u8]) -> std::collections::BTreeSet<u32> {
    use scenario::players_fields::GoalFields;
    let (chunk, _) = unpacked(file, scenario::ChunkKind::Players);
    let fields = scenario::players_fields::read(&chunk).unwrap();
    let gone = |id: u32| world.units().iter().any(|u| u.id == id && u.deleted);
    let mut emptied = std::collections::BTreeSet::new();
    for player in fields.players.iter() {
        for record in player.player.roster.buckets.iter().flat_map(|bucket| bucket.iter()) {
            let Some(unit) = record.complex_unit else { continue };
            let Some(queue) = unit.goal_queues.iter().next() else { continue };
            let failed = queue.goals.iter().any(|goal| match goal.fields {
                GoalFields::AttackUnit { target, .. } => target == u32::MAX,
                GoalFields::BuildRepair { target, .. } => gone(target),
                _ => false,
            });
            if failed {
                emptied.insert(record.rts.unit_id);
            }
        }
    }
    emptied
}

/// What a saved game of `world`, written as `file` and loaded into `again`, lost: a line each.
/// A unit the load itself idles ([`emptied_by_the_load`]) must be back idle with no goal, and
/// with the rest of its fields.
fn lost_in_the_save(world: &World<'_>, file: &[u8], again: &World<'_>) -> Vec<String> {
    let mut lost = Vec::new();
    let emptied = emptied_by_the_load(world, file);
    for player in 0..world.player_count() {
        let (kept, back) = (player_kept(world, player), player_kept(again, player));
        let parted = kept.iter().filter(|k| !back.contains(k));
        let parted = parted.chain(back.iter().filter(|b| !kept.contains(b)));
        lost.extend(parted.map(|line| format!("player {player}: {line}")));
    }
    for unit in world.units().iter().filter(|u| u.alive || !u.deleted) {
        let Some(back) = again.unit(unit.id) else {
            if unit.alive {
                lost.push(format!("unit: {unit:?}"));
            }
            continue;
        };
        let heading = |unit: &Unit| f64::from(heading(&fields_of(unit)).parse::<f32>().unwrap());
        let turn = (heading(unit) - heading(back)).abs();
        if unit.alive && turn.min((turn - 2.0 * std::f64::consts::PI).abs()) > 1.1e-3 {
            lost.push(format!("heading of {:#x}: {turn}", unit.id));
        }
        // Whatever angles it loads with, or the file's own axes, they are the ones it stood by.
        let axes = |world: &World<'_>, unit: &Unit| {
            let rows = world.transformation(unit);
            [0, 1, 2, 4, 5, 6, 8, 9, 10].map(|at| rows[at] + 0.0)
        };
        let (stood, loaded) = (axes(world, unit), axes(again, back));
        if unit.alive && !unit.held && stood != loaded {
            lost.push(format!("axes of {:#x} {}: {stood:?} / {loaded:?}", unit.id, unit.class));
        }
        let (mut kept, held) = (resumed_fields(world, unit), resumed_fields(again, back));
        if unit.alive && emptied.contains(&unit.id) {
            if back.goal.target != game::behavior::Target::None
                || !again.goals_queued(back).is_empty()
            {
                lost.push(format!("{:#x} keeps a goal the original's load empties", unit.id));
            }
            // Idle (5000) and its physics action 3, as the fields print; a unit without a
            // script stays without one.
            if unit.action != 0 {
                kept.insert("action".into(), "action: 5000,".into());
                kept.insert("physics".into(), "physics: Stand,".into());
            }
            kept.retain(|name, _| !["goal", "goal_stamp"].contains(&name.as_str()));
        }
        // The load has a unit whose path search waited stop before it asks again
        // (`ReissuePendingPaths_004a3136` calls `StopMoving` 005e9770, which zeroes `+0x248`), so
        // its blocked time is in the file but starts afresh.
        if world.path_goal(unit.id).is_some() && kept.contains_key("blocked_ms") {
            kept.insert("blocked_ms".into(), "blocked_ms: 0.0,".into());
        }
        // One taken off the map in the save's own tick has asked to leave the active list at the
        // next tick's start (`FUN_00530913`). The load never lists a unit off the map, so the
        // loaded one has nothing to ask for: both are off the list from that start on.
        let unlisted = fields_of(back)["activation"] == "activation: 0,";
        if unit.held && back.held && unlisted {
            kept.insert("leaving".into(), "leaving: false,".into());
        }
        for (field, value) in &kept {
            if held[field] != *value && !cut_short(field, value, &held[field]) {
                let queued = (world.goals_queued(unit), again.goals_queued(back));
                let queued = if field == "goal" { format!("{queued:?}") } else { String::new() };
                let (id, class) = (unit.id, unit.class);
                lost.push(format!(
                    "{field} of {id:#x} {class}: {value} / {} {queued}",
                    held[field]
                ));
            }
        }
    }
    lost
}

/// Each campaign scenario played from its start with its computer players and saved every
/// minute, as the original's saved game and in the port's own format, what a person's game
/// begun from a scenario does each time it saves. Every save loads, in the original's format
/// with no unit refused, stranded or unwritten, every unit by its id with the fields the record
/// keeps, and every player's stockpile, epoch and techs ([`lost_in_the_save`]); in the port's
/// own as the world that went on, field by field and by its digest and checksum
/// ([`loaded_world_matches`]), where no path search waits.
fn every_campaign_s_game_saves_whole(part: usize) {
    let paths = campaign_part(part);
    let Some(data) = data().filter(|_| !paths.is_empty()) else {
        eprintln!("no game/campaigns or game/data; skipping");
        return;
    };
    let computers = |world: &World<'_>| {
        let mask = ((1u32 << world.player_count()) - 1) & !0b11;
        let difficulty = game::computer::Difficulty::Hard;
        game::computer::Computers::new(world, mask, &data.attributes, data.roster, difficulty)
    };
    let (mut added, mut own, mut lost) = (0u32, 0u32, Vec::new());
    for path in &paths {
        let file = fs::read(path).unwrap();
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        with_world(&data, &file, &mut |world, _| {
            let mut players = computers(world);
            for save in 1..=SAVES {
                for _ in 0..BETWEEN_SAVES {
                    world.step_with(&mut |w| players.step(w));
                }
                let mut tell = |line: String| lost.push(format!("{name}, save {save}: {line}"));
                let (written, saved) = save_original(world, &file);
                added += saved.added;
                with_world(&data, &written, &mut |again, loaded| {
                    if loaded.refused + loaded.stranded + saved.unwritten > 0 {
                        tell(format!("{saved:?} {loaded:?}"));
                    }
                    lost_in_the_save(world, &written, again).into_iter().for_each(&mut tell);
                });
                if world.paths().queue().is_empty() {
                    own += 1;
                    let found = with_world(&data, &file, &mut |fresh, _| {
                        loaded_world_matches(world, &mut players, fresh, (&computers, 0))
                    });
                    found.into_iter().for_each(|line| tell(format!("the port's own: {line}")));
                }
            }
        });
    }
    eprintln!("part {part}: {added} units added, {own} saves in the port's own format");
    assert!(lost.is_empty(), "{} lost:\n{}", lost.len(), lost.join("\n"));
    assert!(added > 0, "play made units");
}

in_parts! { every_campaign_s_game_saves_whole:
    every_campaign_s_game_saves_whole_0 0
    every_campaign_s_game_saves_whole_1 1
    every_campaign_s_game_saves_whole_2 2
    every_campaign_s_game_saves_whole_3 3
    every_campaign_s_game_saves_whole_4 4
    every_campaign_s_game_saves_whole_5 5
    every_campaign_s_game_saves_whole_6 6
    every_campaign_s_game_saves_whole_7 7
}
