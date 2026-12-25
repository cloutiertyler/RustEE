//! A scenario or saved game as a world starts it: the file's chunks and its header's settings
//! ([`ScenarioFile`]), and the one start from them ([`world`]), for the app and for every peer of
//! the tools (`cargo lan`, `play`, `parity`, `capture`, `campaigns`). `game::original` restores
//! what the chunks hold; here the header's options come first, as `EEWorld::SetUpGame` has them
//! before the players.

use crate::arena::{Arena, SIGHT_PLAYERS};
use crate::files::database;
use crate::tables::Tables;
use game::civilization::{POWERS_MAX, Power};
use game::world::{PLAYER_COUNT_MAX, World};
use rts_engine::map::Map;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// A scenario's file, read.
#[derive(Debug)]
pub struct ScenarioFile {
    /// The map's side in tiles.
    pub side: u32,
    pub map_chunk: Vec<u8>,
    pub players_chunk: Vec<u8>,
    /// The header's game variant: its gather-time factor (dbgamevariant `0xc4`) and the other
    /// factors the simulation reads, and its calamity damage factor (`0xe0`).
    pub variant: (f32, game::variant::Variant),
    pub damage_factor: f32,
    /// Whether victory is allowed, and the wonders it takes.
    pub victory: (bool, u8),
    pub boxes: FileBoxes,
    /// For all players together (the header's word 7).
    pub population_limit: u32,
    /// The starting and ending epochs (`+0x3e0`, `+0x3e4`), which the world keeps for the
    /// computer players' attack timer.
    pub game_epochs: (i32, i32),
    /// The starting resources (the header's word 6), a place among the presets.
    pub resources: u32,
    /// The difficulty (the header's word 9, `+0x3f8`; 0 to 2): what the editor or the saved
    /// game left there. The combat handicap reads it (`World::set_handicap_level`), while the
    /// file's computer players each play at their own record's.
    pub difficulty: u32,
    /// The lobby teams of the header's seated player blocks, in the blocks' order (0 none):
    /// what the post-game summary shows beside each name.
    pub teams: [u8; 16],
    /// The environment chunk as it restores the environment manager.
    pub environment: Option<game::environment::Environment>,
    /// The header's options' `+0x409`: a saved game's game came from a scenario's file
    /// (`game::scenario_game`).
    pub scenario_game: bool,
    /// Whether the file is a scenario's by its name (`game::original::is_scenario_file`), which
    /// gives every complex unit its class's model scale as it loads (`EEGameStateLoader::Load`
    /// 0053dee3); the caller, who knows the name, sets it.
    pub scenario_file: bool,
    /// The world chunk of a file started from its beginning: its game speed, teams, time of day
    /// and flags stand over the header's, as a saved game's do (`FUN_0053fe1f`, the same for
    /// both). "The basics" runs at 1.5, 75 ms a tick, as its recordings show
    /// (`notes/parity.md` 9.3).
    /// Physics ticks granted when the file was saved and not run (`EEPhysics+0xb8`): two of the
    /// learning campaign's missions hold 15, every other file read 0. A network game runs them
    /// before its first communications tick (`World::run_owed_ticks`), at the rate the file
    /// holds, the second number.
    pub owed_ticks: (u32, u32),
    pub world_chunk: Unpacked,
    /// The effects chunk: the Farms it lists have their stalks (`game::farm_effects`).
    pub effects: Unpacked,
    /// The triggers' chunk, for the rectangle areas of its areas (`game::rectangle_areas`).
    pub triggers: Unpacked,
    /// The chunks a saved game resumes from; none starts the file from its beginning.
    pub saved: Option<SavedChunks>,
}

/// The chunks a saved game resumes from beside its map and players, each unpacked with its
/// version; a file without one leaves it `None`.
#[derive(Debug)]
pub struct SavedChunks {
    pub world: Unpacked,
    pub physics: Unpacked,
    /// The calamities in play (chunk 11, `game::calamity_restore`).
    pub calamities: Unpacked,
}

/// A chunk's body unpacked, with its version, when the file has the chunk.
pub type Unpacked = Option<(Vec<u8>, (u32, u32))>;

/// A campaign's civilization carried into a scenario (`LoadCampaignCivilization_00675f8a`): the
/// person's slot, the powers kept for it and the points kept with them.
#[derive(Clone, Copy, Debug)]
pub struct Carried<'a> {
    pub slot: u8,
    pub powers: &'a [Power],
    pub points: i32,
}

/// What a start takes besides the file.
#[derive(Clone, Copy, Debug)]
pub struct Choices<'a> {
    /// The synchronized generator's state: 1 alone, or what a LAN game starts it from.
    pub seed: u32,
    /// The slots people take, one bit each: a computer player of the file's there is replaced by
    /// a human one as it loads (`World::seat_people`).
    pub people: u32,
    /// The scenario editor's test play.
    pub editor_test: bool,
    /// On only for a single-player game with the option (`EEWorld` 0052eec4).
    pub weather: u8,
    pub carried: Option<Carried<'a>>,
    /// A game saved in play kept as its file has it, without the set-up's orders, for a check
    /// against the file (`World::keep_as_saved`).
    pub as_saved: bool,
    /// The difficulty a campaign is played at, over the file's: `CreateGame_0052599b` copies
    /// the chosen options' for a campaign alone (map source 4, 00525f92), while a scenario or
    /// a saved game (1 and 2, 00525fa3) keeps the header's.
    pub campaign_difficulty: Option<u32>,
}

impl Choices<'_> {
    /// A game from `seed` that nobody sits in.
    pub const fn plain(seed: u32) -> Choices<'static> {
        Choices {
            seed,
            people: 0,
            editor_test: false,
            weather: 0,
            carried: None,
            as_saved: false,
            campaign_difficulty: None,
        }
    }
}

/// The header's option boxes that reach the game (`+0x401`, `+0x402`, `+0x404`, `+0x406`). A
/// file's game takes them from its own header, whatever the room says: `CreateGame` (0052599b)
/// keeps only the seated people's blocks of the room's options beside what the loader read
/// (0053dfe7 through 00524b8f), and raises the reveal (`+0x501`) for a random map alone, so a
/// file's Reveal Map box reveals nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileBoxes {
    pub lock_teams: bool,
    pub lock_speed: bool,
    pub cheat_codes: bool,
    pub custom_civilizations: bool,
}

impl FileBoxes {
    /// The boxes among a header's flags, which hold `+0x400` to `+0x406` and `+0x408`.
    pub fn of(flags: [u8; 8]) -> FileBoxes {
        let boxes = FileBoxes {
            lock_teams: flags[1] != 0,
            lock_speed: flags[2] != 0,
            cheat_codes: flags[4] != 0,
            custom_civilizations: flags[6] != 0,
        };
        assert_eq!(boxes.lock_teams, flags[1] != 0, "`+0x401`");
        assert_eq!(boxes.custom_civilizations, flags[6] != 0, "`+0x406`");
        boxes
    }
}

/// A scenario header's option words as the game takes them
/// (`EEGameOptions::AssignChecked_00524b8f`, [`game::set_up::assign_checked`]), with the lists
/// of starting resources and variants from `root`'s tables.
fn header_options(root: &Path, header: &scenario::Header<'_>) -> Result<[u32; 10], String> {
    let presets = database(root, "dbstartingresources.dat")?;
    let variants = database(root, "dbgamevariant.dat")?;
    let listed = game::variant::count(&variants).map_err(|e| format!("dbgamevariant: {e:?}"))?;
    let count = game::agreed::preset(&presets, 0).map_err(|e| format!("{e:?}"))?.1;
    let words = game::set_up::assign_checked(header.options, count, listed);
    assert!(words[2] == 0 || words[2] < listed, "a variant of the list");
    assert!(words[6] == 0 || words[6] < count, "a preset of the list");
    Ok(words)
}

/// A scenario header's game settings, from its option words in range ([`header_options`]):
/// victory allowed and the wonders it takes, and the population limit.
fn header_settings(header: &scenario::Header<'_>, words: &[u32; 10]) -> ((bool, u8), u32) {
    let wonders = u8::try_from(words[8]).expect("at most thirty");
    let victory = (header.flags[0] != 0, wonders);
    let population_limit = words[7];
    assert!(victory.1 <= game::victory::WONDERS_MAX, "within the game's limit");
    assert!(population_limit <= 100_000, "a bounded limit");
    assert_eq!(victory.0, header.flags[0] != 0, "victory as the header allows it");
    (victory, population_limit)
}

/// Gives the world the scenario's game variant: its gather-time factor and the rest.
fn vary(world: &mut World<'_>, (gather_factor, variant): (f32, game::variant::Variant)) {
    assert!(world.tick() == 0, "before the first tick");
    world.set_gather_factor(gather_factor);
    world.set_variant(variant);
    assert_eq!(world.variant(), variant.sane(), "the variant as the data gives it");
}

/// Gives each player its civilization as the game does: the powers loaded into its record as a
/// premade civilization is (`Record::premade`, `FUN_00668465`), then set up after the
/// population limit, every power first and the population shares last
/// (`World::set_up_civilization`: `Reapply` 00521d1a, `ApplyDeferred` 00521da5).
fn set_up_civilizations(
    world: &mut World<'_>,
    civilizations: &[(u8, Vec<Power>)],
    categories: &[game::civilization::Category],
) {
    use game::civilization_record::{Record, pack};
    for (slot, powers) in civilizations {
        if world.player(*slot).is_some() {
            let codes: Vec<u16> = powers.iter().map(|p| pack(p.category, p.slot)).collect();
            let mut record = Record::premade(categories, &[], &codes);
            world.set_up_civilization(&mut record, *slot, categories);
        }
    }
}

/// The environment manager as the file's environment chunk restores it, if it has one
/// (`EEEnvironmentManager::Restore` 00524223).
fn environment_of(
    parsed: &scenario::Scenario<'_>,
) -> Result<Option<game::environment::Environment>, String> {
    let found = parsed.chunks().flatten().find(|c| c.kind == scenario::ChunkKind::Environment);
    let Some(chunk) = found else { return Ok(None) };
    let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
    chunk.read_into(&mut body).map_err(|e| format!("environment: {e:?}"))?;
    let read =
        scenario::small::read_environment(&body).map_err(|e| format!("environment: {e:?}"))?;
    let restored = game::environment::Environment::restored(&read);
    assert!(restored.is_none_or(|made| made.enabled == 0), "the weather stays off until set");
    assert_eq!(chunk.kind, scenario::ChunkKind::Environment, "the chunk asked for");
    restored.map(Some).ok_or_else(|| "environment: values the game cannot run".to_owned())
}

/// One chunk's body, unpacked, with its version; none when the file has no such chunk.
fn unpack(parsed: &scenario::Scenario<'_>, kind: scenario::ChunkKind) -> Result<Unpacked, String> {
    let Some(chunk) = parsed.chunks().flatten().find(|c| c.kind == kind) else { return Ok(None) };
    let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
    chunk.read_into(&mut body).map_err(|e| format!("{kind:?}: {e:?}"))?;
    assert_eq!(body.len(), chunk.unpacked_bytes() as usize, "the whole chunk");
    assert_eq!(chunk.kind, kind, "the chunk asked for");
    Ok(Some((body, (chunk.major, chunk.minor))))
}

/// What a file's multiplayer chunk (8) restores into the physics object when the original loads
/// it: the generator's state (`RTSPhysics+0x18`) and the current physics tick (`EEPhysics+0x80`).
/// Loading runs after `EEMStartLoading::Execute` (004bee57) has stored the 0x5d's seed in the
/// same word, so the file's wins and the seed is unused; the original counts the tick on
/// (`notes/parity.md` 7.9). The count holds the ticks the file still owes, granted before it was
/// saved ([`ScenarioFile::owed_ticks`]); the world counts those as it runs them, so they are
/// left out here. Without the chunk, `None`: the seed stands and the count starts at 0.
pub fn physics_start(bytes: &[u8]) -> Result<Option<(u32, u32)>, String> {
    let parsed = scenario::Scenario::parse(bytes).map_err(|e| format!("scenario: {e:?}"))?;
    let chunk = unpack(&parsed, scenario::ChunkKind::Other(8))?;
    let Some((body, version)) = chunk else { return Ok(None) };
    let physics =
        scenario::physics::read(&body, version).map_err(|e| format!("multiplayer chunk: {e:?}"))?;
    let run = physics.physics_tick.checked_sub(physics.owed_ticks);
    let run = run.ok_or("multiplayer chunk: more ticks owed than granted")?;
    assert!(physics.random_state < 1 << 31, "a generator state is below 2^31");
    assert!(!body.is_empty(), "a chunk was read");
    Ok(Some((physics.random_state, run)))
}

/// The ticks the game of the scenario or saved game `bytes` had run (`EEPhysics+0xb4`), which a
/// load restores and play counts on ("Dumped on PT", 00545ebf); 0 without the chunk.
pub fn ticks_run_of(bytes: &[u8]) -> Result<u32, String> {
    let parsed = scenario::Scenario::parse(bytes).map_err(|e| format!("scenario: {e:?}"))?;
    let Some((body, version)) = unpack(&parsed, scenario::ChunkKind::Other(8))? else {
        return Ok(0);
    };
    let fields = scenario::physics_fields::read(&body, version)
        .map_err(|e| format!("multiplayer chunk: {e:?}"))?;
    assert!(!body.is_empty(), "a chunk was read");
    assert_eq!(fields.ee.counters.len(), 6, "+0xb4 to +0xc8");
    Ok(fields.ee.counters[0])
}

/// The physics ticks the scenario or saved game `bytes` owes ([`ScenarioFile::owed_ticks`]).
pub fn owed_ticks_of(bytes: &[u8]) -> Result<u32, String> {
    let parsed = scenario::Scenario::parse(bytes).map_err(|e| format!("scenario: {e:?}"))?;
    let (owed, _) = owed_ticks(&parsed)?;
    assert!(!bytes.is_empty(), "a file");
    assert!(owed <= game::start::OWED_TICKS_MAX, "within the limit");
    Ok(owed)
}

/// The physics ticks a file owes ([`ScenarioFile::owed_ticks`]): at most what one communications
/// tick can grant. With them the rate they run at.
fn owed_ticks(parsed: &scenario::Scenario<'_>) -> Result<(u32, u32), String> {
    use rts_engine::time::{RATE_MAX, RATE_MIN, RATE_STANDARD};
    let Some((body, version)) = unpack(parsed, scenario::ChunkKind::Other(8))? else {
        return Ok((0, RATE_STANDARD));
    };
    let physics =
        scenario::physics::read(&body, version).map_err(|e| format!("multiplayer chunk: {e:?}"))?;
    if physics.owed_ticks > game::start::OWED_TICKS_MAX {
        return Err(format!("multiplayer chunk: {} ticks owed", physics.owed_ticks));
    }
    let rate = physics.rate;
    if physics.owed_ticks > 0 && !(RATE_MIN..=RATE_MAX).contains(&rate) {
        return Err(format!("multiplayer chunk: ticks owed at a rate of {rate}"));
    }
    assert!(!body.is_empty(), "a chunk was read");
    assert!(physics.owed_ticks <= game::start::OWED_TICKS_MAX, "checked above");
    Ok((physics.owed_ticks, rate.clamp(RATE_MIN, RATE_MAX)))
}

/// Which of a file's sixteen option blocks are free (`+0x36`, the third flag byte; cleared on
/// an occupied block, 0067d57f), as `CreateGame` reads them from the loaded game's options to
/// walk the people over them (`lockstep::original_lobby::file_players`).
pub fn free_blocks(bytes: &[u8]) -> Result<[bool; 16], String> {
    let parsed = scenario::Scenario::parse(bytes).map_err(|e| format!("scenario: {e:?}"))?;
    let header =
        scenario::header::read(parsed.header_bytes).map_err(|e| format!("header: {e:?}"))?;
    let free = core::array::from_fn(|block| header.options.players[block].flags[2] != 0);
    assert_eq!(header.options.players.len(), 16, "sixteen blocks");
    assert!(!bytes.is_empty(), "a file");
    Ok(free)
}

/// The names of a file's players, nature's first, by which a saved game's people find theirs
/// (`lockstep::original_lobby::saved_players`).
pub fn player_names(bytes: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let parsed = scenario::Scenario::parse(bytes).map_err(|e| format!("scenario: {e:?}"))?;
    let chunk = unpack(&parsed, scenario::ChunkKind::Players)?.ok_or("missing players chunk")?.0;
    let mut names = Vec::new();
    let mut each = |player: scenario::players::Player<'_>| names.push(player.name.to_vec());
    scenario::players::read(&chunk, &mut each, &mut |_| {})
        .map_err(|e| format!("players: {e:?}"))?;
    names.truncate(17);
    assert!(names.len() <= 17, "nature and sixteen players");
    assert!(!bytes.is_empty(), "a file");
    Ok(names)
}

impl ScenarioFile {
    /// Reads the scenario or saved game `bytes`, its header's options as the game takes them.
    pub fn read(root: &Path, bytes: &[u8]) -> Result<ScenarioFile, String> {
        let parsed = scenario::Scenario::parse(bytes).map_err(|e| format!("scenario: {e:?}"))?;
        // Every chunk must be one the loader takes (`LoadSavedGameChunk_0053db9c`).
        parsed.check_dispatch().map_err(|e| format!("Load game file is corrupt: {e:?}"))?;
        let mut map = unpack(&parsed, scenario::ChunkKind::Map)?.ok_or("missing map chunk")?.0;
        crate::tables::mend_terrains(&database(root, "dbterrain.dat")?, &mut map)?;
        let players = unpack(&parsed, scenario::ChunkKind::Players)?;
        let players_chunk = players.ok_or("missing players chunk")?.0;
        let source = scenario::map::Map::parse(&map).map_err(|e| format!("map: {e:?}"))?;
        let side = source.side_a + source.side_b;
        let words = header_options(root, &parsed.header)?;
        let factors = game::variant::read(&database(root, "dbgamevariant.dat")?, words[2])
            .map_err(|e| format!("dbgamevariant: {e:?}"))?;
        let (victory, population_limit) = header_settings(&parsed.header, &words);
        // Words 4 and 5 are written signed (`EEGameOptions::Save`).
        let signed = |word: u32| i32::from_le_bytes(word.to_le_bytes());
        let world_chunk = unpack(&parsed, scenario::ChunkKind::World)?;
        if let Some((body, version)) = &world_chunk {
            scenario::world::read(body, *version).map_err(|e| format!("world chunk: {e:?}"))?;
        }
        let owed_ticks = owed_ticks(&parsed)?;
        let header = scenario::header::read(parsed.header_bytes).map_err(|e| format!("{e:?}"))?;
        let mut teams = [0u8; 16];
        let seated = header.options.players.iter().filter(|p| p.flags[2] == 0);
        for (team, player) in teams.iter_mut().zip(seated) {
            // `words[2]` is the block's `+0x28`.
            *team = u8::try_from(player.words[2]).unwrap_or(0);
        }
        assert!(side > 0, "a map with tiles");
        assert!(!players_chunk.is_empty(), "players to start");
        Ok(ScenarioFile {
            side,
            owed_ticks,
            map_chunk: map,
            players_chunk,
            variant: (factors.gather, factors.variant),
            damage_factor: factors.calamity_damage,
            victory,
            boxes: FileBoxes::of(header.options.flags),
            population_limit,
            game_epochs: (signed(words[4]), signed(words[5])),
            resources: words[6],
            difficulty: words[9],
            environment: environment_of(&parsed)?,
            scenario_game: header.options.flag_409 != 0,
            scenario_file: false,
            teams,
            world_chunk,
            effects: unpack(&parsed, scenario::ChunkKind::Effects)?,
            triggers: unpack(&parsed, scenario::ChunkKind::Scenario)?,
            saved: None,
        })
    }

    /// No file: what stands in for one in a game built otherwise, on a map `side` tiles across.
    pub fn none(side: u32, damage_factor: f32) -> ScenarioFile {
        let none = ScenarioFile {
            side,
            owed_ticks: (0, rts_engine::time::RATE_STANDARD),
            map_chunk: Vec::new(),
            players_chunk: Vec::new(),
            variant: (1.0, game::variant::Variant::NEUTRAL),
            damage_factor,
            victory: (false, 0),
            boxes: FileBoxes::of([0; 8]),
            population_limit: 0,
            game_epochs: (0, i32::from(game::techs::EPOCH_COUNT) - 1),
            resources: 0,
            difficulty: 0,
            environment: None,
            scenario_game: false,
            scenario_file: false,
            teams: [0; 16],
            world_chunk: None,
            effects: None,
            triggers: None,
            saved: None,
        };
        assert!(side > 0, "a map with tiles");
        assert!(damage_factor > 0.0, "a damage factor");
        none
    }

    /// Takes the file as a saved game in the original's format (`bytes`, the same file it was
    /// read from): [`world`] then resumes it where it was saved, with its clock, its units' ids,
    /// places and health, its players' state and its world settings, rather than starting it
    /// from the beginning.
    pub fn resume(&mut self, bytes: &[u8]) -> Result<(), String> {
        let parsed = scenario::Scenario::parse(bytes).map_err(|e| format!("saved game: {e:?}"))?;
        let world = unpack(&parsed, scenario::ChunkKind::World)?;
        let physics = unpack(&parsed, scenario::ChunkKind::Other(8))?;
        let calamities = unpack(&parsed, scenario::ChunkKind::Calamities)?;
        if let Some((body, version)) = &world {
            scenario::world::read(body, *version).map_err(|e| format!("world chunk: {e:?}"))?;
        }
        if let Some((body, version)) = &physics {
            scenario::physics::read(body, *version).map_err(|e| format!("physics: {e:?}"))?;
        }
        assert!(!self.players_chunk.is_empty(), "read from the same file");
        assert!(world.as_ref().is_none_or(|w| !w.0.is_empty()), "its teams' count at least");
        assert!(physics.as_ref().is_none_or(|p| p.0.len() >= 140 - 1), "a whole multiplayer chunk");
        self.saved = Some(SavedChunks { world, physics, calamities });
        Ok(())
    }

    /// The starting-resources preset the computer players play by
    /// (`game::computer::Computers::set_resources`): the header's (`DAT_009187fc`), but a
    /// scenario's game, or one saved from it, is no deathmatch (00431141, `DAT_00918819`).
    pub fn computers_resources(&self) -> Option<u32> {
        let scenario = self.scenario_file || self.scenario_game;
        let deathmatch = self.resources == game::computer::DEATHMATCH_RESOURCES;
        let preset = (!scenario || !deathmatch).then_some(self.resources);
        assert!(preset.is_some() || scenario, "a saved random map keeps its own");
        assert!(preset.is_none_or(|p| p == self.resources), "the header's");
        preset
    }

    /// Each player's civilization: a scenario keeps each with its powers (FUN_00521b50); a
    /// player whose record keeps none is given the civilization file of its civilization's
    /// name. The `carried` one replaces its slot's (`EEApplyCivilizationFile` 00668465).
    pub fn civilizations(
        &self,
        tables: &Tables,
        carried: Option<Carried<'_>>,
    ) -> Vec<(u8, Vec<Power>)> {
        let mut chosen: BTreeMap<u8, Vec<Power>> = BTreeMap::new();
        let mut found = |p: scenario::players::Player<'_>| {
            let Some(slot) = u8::try_from(p.index).ok().filter(|slot| *slot != 0) else { return };
            let own: Vec<Power> = p.power_codes().take(POWERS_MAX).map(Power::of).collect();
            let name = String::from_utf8_lossy(p.civilization);
            let name = name.trim_end_matches('\0');
            let from_file = || crate::tables::powers_of(name, &tables.civilizations);
            let powers = if own.is_empty() { from_file() } else { Some(own) };
            if let Some(powers) = powers {
                chosen.insert(slot, powers);
            }
        };
        // A chunk that does not read gives none here and is refused as the world loads.
        let _ = scenario::players::read(&self.players_chunk, &mut found, &mut |_| {});
        if let Some(carried) = carried {
            chosen.insert(carried.slot, carried.powers.to_vec());
        }
        assert!(chosen.len() <= PLAYER_COUNT_MAX, "one each at most");
        assert!(chosen.values().all(|p| p.len() <= POWERS_MAX), "bounded lists");
        chosen.into_iter().collect()
    }
}

impl ScenarioFile {
    /// The players the file holds, the world's slot among them, which are all its game has
    /// (`EEPPlayerHelper` makes as many as the chunk's first word says, `DAT_009183cc`). A
    /// scenario has all 17; a random map's saved game only its seats and the world, and a
    /// player drawn from the rest would be nobody.
    fn slots(&self) -> Result<u8, String> {
        let word = self.players_chunk.first_chunk::<4>().ok_or("players: no count")?;
        let count = u32::from_le_bytes(*word);
        let known = u8::try_from(count).ok().filter(|_| (2..=SIGHT_PLAYERS).contains(&count));
        let slots = known.ok_or_else(|| format!("players: {count} of them"))?;
        assert!(slots >= 2, "the world and somebody");
        assert!(u32::from(slots) <= SIGHT_PLAYERS, "a sight each");
        Ok(slots)
    }
}

/// The world of `file` at its start, or where it was saved, in `arena`, by the rules of `tables`.
/// The arena is sized for the file's map.
pub fn world<'a>(
    (tables, arena): (&'a Tables, &'a mut Arena),
    file: &ScenarioFile,
    choices: Choices<'_>,
) -> Result<Box<World<'a>>, String> {
    let source = scenario::map::Map::parse(&file.map_chunk).map_err(|e| format!("map: {e:?}"))?;
    let lent = arena.lend();
    let mut map = Map::load(&source, &tables.terrain_classes, SIGHT_PLAYERS, lent.map)
        .map_err(|e| format!("map: {e:?}"))?;
    game::cliffs::restore(&mut map, &source, &tables.terrain_classes, &tables.cliff_sets);
    let slots = file.slots()?;
    let rules = tables.rules();
    // On the heap from here on: passed by value, a debug build copies its megabytes into every
    // caller's frame, more than the main thread's 8 MB holds (`crates/app/tests/main_stack.rs`).
    let (units, stats) = (lent.units, lent.stats);
    let mut world = Box::new(World::new(choices.seed, slots, map, rules, units, stats, lent.path));
    world.set_editor_test_play(choices.editor_test);
    tables.lend(&mut world);
    world.set_animals(&tables.animals, lent.herds);
    world.set_scenario_game(file.scenario_game);
    world.seat_people(choices.people);
    if let Some((body, version)) = &file.triggers {
        world.list_rectangle_areas(body, *version).map_err(|e| format!("areas: {e:?}"))?;
    }
    if choices.as_saved {
        world.keep_as_saved();
        // The strandings are the end of the set-up, and take soldiers out of their requests.
        world.keep_cliff_strandings();
    }
    world.set_game_epochs(file.game_epochs.0, file.game_epochs.1);
    let chosen = choices.campaign_difficulty.filter(|_| file.saved.is_none());
    world.set_handicap_level(chosen.unwrap_or(file.difficulty));
    let civilizations = file.civilizations(tables, choices.carried);
    restore(&mut world, file, (&civilizations, &tables.categories))?;
    // A computer player plays by the table its file was made with (`EEComputerPlayer::Load`).
    world
        .restore_tuning(&file.players_chunk, &tables.attributes)
        .map_err(|e| format!("players: {e:?}"))?;
    // A saved game's tiles hold the players' fog images (`EETile::Restore` 00516c5a).
    let mut images = Vec::new();
    if file.saved.is_some() {
        scenario::map_fields::doppelgangers(&source, &mut |_, _, record| images.push(record));
    }
    world.restore_fog_images(&images);
    // The carried civilization's points, added as `EECivilization::AddPoints_00521b3f` adds
    // them, when there are any.
    if let Some(carried) = choices.carried.filter(|c| c.points != 0) {
        world.add_civilization_points(
            carried.slot,
            u32::from_ne_bytes(carried.points.to_ne_bytes()),
        );
    }
    if let Some(environment) = file.environment {
        world.restore_environment(environment);
    }
    world.set_weather(choices.weather);
    // The in-game civilization purchase prices and applies powers with the categories
    // (`game::civilization_purchase`).
    world.set_civilization_rules(&tables.categories, file.boxes.custom_civilizations);
    assert_eq!(world.options().teams_locked != 0, file.boxes.lock_teams, "the header's");
    assert_eq!(world.player_count(), slots, "a slot for every player of the file");
    assert!(file.saved.is_some() || world.tick() == 0, "a fresh scenario starts at 0");
    assert_eq!(world.map().side(), file.side, "the file's map");
    Ok(world)
}

/// Starts a scenario, or resumes a saved game, in a world that holds only its map
/// (`game::original::load`, the one start): the header's population limit, variant and victory
/// first (the limit before the civilizations, whose population bonus is a share of it), which a
/// saved game's world chunk overrides where it has one; then the units with their file ids and
/// health, those off the map held, and the players' stances, stockpiles, epochs and tech trees;
/// then each player's civilization bonuses.
///
/// One start for both: a fresh scenario is a saved game with no clock and no calamity in play.
fn restore(
    world: &mut World<'_>,
    file: &ScenarioFile,
    (civilizations, categories): (&[(u8, Vec<Power>)], &[game::civilization::Category]),
) -> Result<(), String> {
    let fresh = SavedChunks { world: None, physics: None, calamities: None };
    let saved = file.saved.as_ref().unwrap_or(&fresh);
    world.set_owed_ticks(file.owed_ticks);
    world.set_population_limit(file.population_limit);
    vary(world, file.variant);
    world.set_conquest(file.victory.0);
    world.set_wonders_needed(file.victory.1);
    let physics =
        saved.physics.as_ref().map(|(body, version)| scenario::physics::read(body, *version));
    let physics = physics.transpose().map_err(|e| format!("physics: {e:?}"))?;
    let chunk = if file.saved.is_some() { &saved.world } else { &file.world_chunk };
    let settings = chunk.as_ref().map(|(body, version)| scenario::world::read(body, *version));
    let settings = settings.transpose().map_err(|e| format!("world chunk: {e:?}"))?;
    // Cheat codes are the header's where no world chunk says otherwise (0053fe1f).
    let mut options = world.options();
    options.cheats_allowed = u8::from(file.boxes.cheat_codes);
    world.set_options(options);
    let files = (physics.as_ref(), settings.as_ref());
    let loaded = game::original::load_named(world, &file.players_chunk, files, file.scenario_file)
        .map_err(|e| format!("saved game: {e:?}"))?;
    // Lock Teams is the header's even so: the chunk's goes where nothing reads it.
    let mut options = world.options();
    options.teams_locked = u8::from(file.boxes.lock_teams);
    world.set_options(options);
    world.start_variant_hit_points(true);
    restore_farm_effects(world, file)?;
    // The calamities in play, once their units exist (`EEPCalamityHelper::Restore`).
    if let Some((body, version)) = &saved.calamities {
        world.restore_calamities(body, *version).map_err(|e| format!("calamities: {e:?}"))?;
    }
    world.with_file_s_computers(&file.players_chunk, &mut |world| {
        set_up_civilizations(world, civilizations, categories);
    });
    // Each player's queued levels, at the prices its civilization leaves it.
    world.rebuy_loaded_levels();
    if file.saved.is_some() {
        keep_saved_civilizations(world, &file.players_chunk)?;
    }
    // Every unit's saved ratios, against its class's maxima as the set-up leaves them
    // (`NotifyPlayersLoaded` 00531079, near the end of `SetUpGame` 0052e7c8).
    world.convert_loaded_ratios(&file.players_chunk).map_err(|e| format!("players: {e:?}"))?;
    assert_eq!(world.tick(), loaded.tick, "the clock is the saved game's");
    assert!(physics.is_some() || loaded.tick == 0, "no multiplayer chunk, no time played");
    assert!(world.units().iter().all(|u| u.owner < world.player_count()), "owners in the game");
    assert_eq!(world.units().len(), (loaded.placed + loaded.held) as usize, "every unit counted");
    Ok(())
}

/// The Farms the file's effects chunk lists have their effects, and no others
/// (`EEEffectManager::Restore` 004fbf64).
fn restore_farm_effects(world: &mut World<'_>, file: &ScenarioFile) -> Result<(), String> {
    const FARM_EFFECT: u32 = 0x29;
    let Some((body, version)) = &file.effects else { return Ok(()) };
    let effects = scenario::effect_fields::read(body, *version);
    let effects = effects.map_err(|e| format!("effects: {e:?}"))?;
    let farms = effects.iter().filter(|effect| effect.code == FARM_EFFECT);
    let listed: BTreeSet<u32> =
        farms.map(|effect| u32::from_le_bytes(effect.base.unit.to_le_bytes())).collect();
    world.restore_farm_effects(&|id| listed.contains(&id));
    assert!(body.len() >= 12, "the next id and the two counts");
    assert!(listed.len() <= effects.count() as usize, "an effect a Farm");
    Ok(())
}

/// Each player of a saved game keeps its civilization record as the file holds it (step 15,
/// `FUN_00521b50`: its codes, points, flags and name), the codes its setup applied being the
/// same (`World::keep_loaded_civilization`).
fn keep_saved_civilizations(world: &mut World<'_>, players_chunk: &[u8]) -> Result<(), String> {
    use game::civilization_record::Record;
    let fields = scenario::players_fields::read(players_chunk).map_err(|e| format!("{e:?}"))?;
    let mut kept = 0u32;
    for (slot, player) in (0u8..).zip(fields.players.iter()) {
        if world.player(slot).is_none() {
            continue;
        }
        let saved = player.player.civilization;
        let word = |w: u32| i32::from_ne_bytes(w.to_ne_bytes());
        let codes = saved.powers.iter().filter_map(|code| u16::try_from(code).ok());
        let record = Record::restored(
            codes,
            (word(saved.word_34), word(saved.word_38)),
            (saved.flags[0] != 0, saved.flags[1] != 0),
            saved.name,
        );
        world.keep_loaded_civilization(slot, &record);
        kept += 1;
    }
    assert!(kept as usize <= PLAYER_COUNT_MAX, "a record a player");
    Ok(())
}
