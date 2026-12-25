//! A random-map game built from the setup's settings (`crate::setup`, `notes/interface.md` 8):
//! the settings as the game every player agreed (`game::agreed`), the map generated from the
//! user's scripts (`world_builder::map`), and each playing slot as the interface shows it. The
//! result is owned data the scene (`crate::scene`) and the simulation (`crate::sim`) build from.

use crate::setup::{Kind, Problem, Settings, Setup};
use game::agreed::{Agreed, Terms};
use game::create_game::{BLOCKS, Block, COMPUTER, PERSON, SPECTATOR};
use std::path::Path;
use world_builder::files::database;
pub use world_builder::map::SCRIPTS;

/// One player of the game, by world slot (the first is slot 1).
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    /// The setup slot it came from.
    pub slot: u8,
    /// A person (type 1 or 2), a computer player otherwise.
    pub human: bool,
    /// A person who watches (type 2): seated, out of the game, with no start.
    pub observer: bool,
    /// The premade civilization's name (`dbpremadecivs`), as civilization files are named.
    pub civilization: String,
    /// Its colour (`dbcolortable`, 0 to 1 a channel).
    pub colour: [f32; 3],
    /// Where the colour table first has that colour ([`colour_index`]), which a saved game's
    /// header says of the player.
    pub colour_index: u8,
    pub team: u8,
    pub epoch: u8,
    pub stockpile: [i32; game::world::STOCKPILE_SLOTS],
}

/// A generated game, ready to build.
#[derive(Clone, Debug)]
pub struct Skirmish {
    /// The map, with every unit the generator placed.
    pub map: world_builder::map::Map,
    /// The agreed game's options as the world takes them.
    pub terms: Terms,
    pub players: Vec<Player>,
    pub settings: Settings,
    /// The map type's name (its script's file name).
    pub name: String,
    /// Where the camera opens for each player, in slot order (`random_map::pipeline::camera`).
    pub cameras: Vec<[f32; 3]>,
}

impl Skirmish {
    /// The map's side in tiles.
    pub fn map_side(&self) -> u32 {
        let side = self.map.side * 2;
        assert_eq!(self.map.terrains.len(), (side * side) as usize, "a terrain per tile");
        let vertices = ((side + 1) * (side + 1)) as usize;
        assert_eq!(self.map.heights.len(), vertices, "a height per vertex");
        assert!(self.map.heights.iter().all(|h| h.is_finite()), "heights are numbers");
        side
    }

    /// The players with the world: the world's slot 0 and one slot each.
    pub fn slot_count(&self) -> u8 {
        let count = u8::try_from(self.players.len() + 1).expect("at most sixteen players");
        assert!(count >= 3, "the world and two players at least");
        assert!(usize::from(count) <= game::world::PLAYER_COUNT_MAX);
        // One person alone, or several over the network (`crate::won::peer`).
        assert!(self.players.iter().any(|p| p.human), "a person plays");
        count
    }
}

/// Whether a map script names the generator the game has (`EERandomMap::Initialize` 0066d6ac
/// asks each script's lines, split into words, for `UseMapGenerator` and a loaded plug-in's
/// name; the base game ships one, `Default`).
fn names_generator(script: &[u8]) -> bool {
    let text = String::from_utf8_lossy(script);
    let named = text.lines().take(100_000).any(|line| {
        let mut words = line.split_whitespace();
        words.next() == Some("UseMapGenerator")
            && words.next().is_some_and(|w| w.trim_matches('"') == "Default")
    });
    assert!(!named || script.len() > "UseMapGenerator".len(), "a line names it");
    named
}

/// The map types (`EERandomMap::Initialize` 0066d6ac): the scripts at the top of the scripts
/// folder (the folders beside them hold their includes) that name a generator the game has
/// ([`names_generator`]), sorted. The original shows each by its `StringTableID` string, which
/// for the shipped seven (27000 to 27006) is the script's own name, and by that name when it
/// gives none; the port shows the script's name for all.
pub fn map_types(root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(root.join(SCRIPTS)) else { return Vec::new() };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("rmv")))
        .filter(|p| std::fs::read(p).is_ok_and(|script| names_generator(&script)))
        .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .take(256)
        .collect();
    names.sort();
    assert!(names.len() <= 256, "a few map types");
    assert!(names.windows(2).all(|w| w[0] < w[1]), "sorted, each once");
    assert!(names.iter().all(|n| !n.is_empty()), "named map types");
    names
}

/// The game the settings describe, as every player agrees it: the slots as CreateGame's blocks,
/// the options word for word, and the lobby's boxes. `script` is the map type's name. A slot
/// whose citizens are 0, as only a setup text from elsewhere leaves it, is uncapped.
pub fn agreed<'a>(settings: &Settings, script: &'a [u8]) -> Agreed<'a> {
    use crate::lobby_messages::Check;
    let mut blocks = [Block::OPEN; BLOCKS];
    let slots = settings.slots.iter().zip(settings.extras.citizens);
    for (block, (slot, citizens)) in blocks.iter_mut().zip(slots) {
        let kind = match slot.kind {
            Kind::Human => PERSON,
            Kind::Computer => COMPUTER,
            Kind::Observer => SPECTATOR,
            Kind::Open => Block::OPEN.kind,
            Kind::Closed => Block::OPEN.kind + 1,
        };
        let uncapped = citizens == 0 && slot.kind.plays();
        let citizens = if uncapped { u32::MAX } else { u32::from(citizens) };
        *block = Block { kind, colour: slot.colour, team: slot.team, citizens, local: false };
    }
    let checked = |check: Check| settings.extras.checks[check.index()];
    let game = Agreed {
        map: script,
        seed: settings.seed,
        blocks,
        speed: u32::from(settings.speed),
        map_size: u32::from(settings.map_size),
        starting_epoch: u32::from(settings.epoch_start),
        ending_epoch: u32::from(settings.epoch_end),
        variant: u32::from(settings.variant),
        resources: u32::from(settings.resources),
        population_limit: settings.population_limit,
        wonders: u32::from(settings.wonders),
        difficulty: u32::from(settings.difficulty),
        victory: settings.victory,
        lock_teams: checked(Check::LockTeams),
        reveal_map: checked(Check::RevealMap),
        cheat_codes: checked(Check::CheatCodes),
        custom_civilizations: checked(Check::TeamIslands),
    };
    let seated = settings.slots.iter().filter(|s| s.kind.seated()).count();
    assert_eq!(game.blocks.iter().filter(|b| b.seated()).count(), seated, "the same seats");
    assert!(!game.map.is_empty(), "a map type's name");
    game
}

/// Builds the game `settings` ask for from the user's files under `root`: generates the map
/// for the players in slot order, paints and places it, and starts each player.
pub fn build(
    root: &Path,
    settings: &Settings,
    choices: &crate::setup::Choices,
) -> Result<Skirmish, String> {
    let setup = Setup { settings: settings.clone(), choices: choices.clone() };
    // Two people in one colour or everyone on one team is for whoever starts the game to refuse:
    // the form does, and a game somebody else hosts is played as its host started it.
    match setup.check() {
        Ok(()) | Err(Problem::SameColour | Problem::OneTeam) => {}
        Err(problem) => return Err(format!("the setup cannot start: {problem:?}")),
    }
    let names = map_types(root);
    let name = names.get(usize::from(settings.map_type)).ok_or("no such map type")?.clone();
    let game = agreed(settings, name.as_bytes());
    let terms = world_builder::agreed_game::terms(root, &game)?;
    let wanted = world_builder::agreed_game::wanted(&game, &terms);
    let map = world_builder::map::generate(root, &wanted, &mut |_| Ok(()))?;
    let players = players(root, &setup, &terms)?;
    // Each seat's camera: a player's start, an observer's the map's own (no viewer).
    let mut starts = map.cameras.iter();
    let cameras = players
        .iter()
        .map(|p| if p.observer { None } else { starts.next() }.copied())
        .map(|camera| camera.unwrap_or(map.watcher_camera))
        .collect();
    let skirmish = Skirmish { map, terms, players, settings: settings.clone(), name, cameras };
    let placed = usize::from(skirmish.terms.seats.placed());
    assert_eq!(skirmish.players.iter().filter(|p| !p.observer).count(), placed);
    let seats = skirmish.players.len();
    assert!(skirmish.map.units.iter().all(|u| usize::from(u.owner) <= seats), "owners");
    Ok(skirmish)
}

/// The players in slot order: kind, civilization name, team, the starting epoch and stockpile of
/// the terms, and the colour CreateGame gives the seat: a person's own, a computer's and an
/// observer's the first no person holds (`game::create_game`).
fn players(root: &Path, setup: &Setup, terms: &Terms) -> Result<Vec<Player>, String> {
    let civilizations = premade_names(root)?;
    let colours = colour_table(root)?;
    let made: Vec<Player> = terms
        .seats
        .seats()
        .iter()
        .map(|seat| {
            let slot = setup.settings.slots[usize::from(seat.block)];
            let colour = colours.get(usize::from(seat.colour)).copied().unwrap_or([1.0; 3]);
            Player {
                slot: seat.block,
                human: seat.kind != COMPUTER,
                observer: seat.kind == SPECTATOR,
                civilization: civilizations
                    .get(usize::from(slot.civilization))
                    .cloned()
                    .unwrap_or_default(),
                colour,
                colour_index: colour_index(&colours, colour),
                team: seat.team,
                epoch: terms.epochs.0,
                stockpile: terms.stockpile,
            }
        })
        .collect();
    assert!(made.iter().any(|p| p.human), "the person plays");
    assert!(made.iter().all(|p| p.epoch < crate::setup::EPOCHS), "real epochs");
    assert_eq!(made.iter().filter(|p| !p.observer).count(), setup.playing().count());
    Ok(made)
}

/// The starting resources the lobby lists: `dbstartingresources` records with an index, in file
/// order **[likely: the loader `FUN_004d4bc3` appends them]**; food, wood, stone, gold, iron.
pub fn starting_resources(root: &Path) -> Result<Vec<[i32; 5]>, String> {
    use db::generated::dbstartingresources::{RECORD_BYTES, Row};
    let bytes = database(root, "dbstartingresources.dat")?;
    let table = db::Table::parse(&bytes, RECORD_BYTES).map_err(|e| format!("{e:?}"))?;
    let found: Vec<[i32; 5]> = (0..table.count())
        .filter_map(|p| table.record(p).and_then(Row::new))
        .filter(|r| r.index() >= 0)
        .map(|r| [r.food(), r.wood(), r.stone(), r.gold(), r.iron()])
        .collect();
    assert!(found.len() <= table.count() as usize, "a record each at most");
    assert!(found.iter().flatten().all(|v| *v >= 0), "amounts are not negative");
    assert!(found.len() < 256, "a few presets");
    Ok(found)
}

/// The premade civilizations' names (`dbpremadecivs`), by position.
pub fn premade_names(root: &Path) -> Result<Vec<String>, String> {
    use db::generated::dbpremadecivs::{RECORD_BYTES, Row};
    let bytes = database(root, "dbpremadecivs.dat")?;
    let table = db::Table::parse(&bytes, RECORD_BYTES).map_err(|e| format!("{e:?}"))?;
    let names: Vec<String> = (0..table.count())
        .filter_map(|p| table.record(p).and_then(Row::new))
        .map(|r| String::from_utf8_lossy(r.name()).trim_end_matches('\0').to_string())
        .collect();
    assert!(names.len() <= table.count() as usize);
    assert!(names.iter().all(|n| !n.ends_with('\0')), "no padding");
    assert!(names.len() < 256, "a few civilizations");
    Ok(names)
}

/// The first position in the colour `table` whose three channels are exactly `colour`'s, 0 when
/// none is (`EEColorTable::FindIndex` 004d063f).
pub fn colour_index(table: &[[f32; 3]], colour: [f32; 3]) -> u8 {
    assert!(table.len() < 256, "a small table");
    #[allow(clippy::float_cmp, reason = "the original compares the channels exactly")]
    let found = table.iter().position(|entry| *entry == colour).unwrap_or(0);
    assert!(found == 0 || found < table.len(), "a record of the table");
    u8::try_from(found).expect("a small table")
}

/// The player colours (`dbcolortable`), by position.
pub fn colour_table(root: &Path) -> Result<Vec<[f32; 3]>, String> {
    use db::generated::dbcolortable::{RECORD_BYTES, Row};
    let bytes = database(root, "dbcolortable.dat")?;
    let table = db::Table::parse(&bytes, RECORD_BYTES).map_err(|e| format!("{e:?}"))?;
    let channel = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 1.0 };
    let colours: Vec<[f32; 3]> = (0..table.count())
        .filter_map(|p| table.record(p).and_then(Row::new))
        .map(|r| [channel(r.red()), channel(r.green()), channel(r.blue())])
        .collect();
    assert!(colours.len() <= table.count() as usize);
    assert!(colours.iter().flatten().all(|c| (0.0..=1.0).contains(c)), "fractions");
    assert!(colours.len() < 256, "a small table");
    Ok(colours)
}

/// What the user's data offers the setup: map types, resources, civilizations, the listed
/// variants, and the population limit's range and default (`dbworld` rows 26 and 27).
pub fn choices(root: &Path) -> Result<crate::setup::Choices, String> {
    use db::generated::dbgamevariant;
    let variants_bytes = database(root, "dbgamevariant.dat")?;
    let variants = db::Table::parse(&variants_bytes, dbgamevariant::RECORD_BYTES)
        .map_err(|e| format!("{e:?}"))?;
    let listed: Vec<u8> = (0..variants.count().min(64))
        .filter(|p| {
            variants.record(*p).and_then(dbgamevariant::Row::new).is_some_and(|r| r.listed())
        })
        .filter_map(|p| u8::try_from(p).ok())
        .collect();
    let (population, population_default) = population_range(root)?;
    let count = |n: usize| u8::try_from(n.min(255)).expect("clamped");
    let made = crate::setup::Choices {
        map_types: u16::try_from(map_types(root).len()).expect("a few"),
        resources: count(starting_resources(root)?.len()),
        variants: listed,
        population,
        population_default,
        citizens: starting_citizens(root),
    };
    assert!(made.population.0 <= made.population.1, "a range");
    assert!(made.variants.iter().all(|v| u32::from(*v) < variants.count()), "variants that exist");
    Ok(made)
}

/// The citizens count each block of the lobby starts with: `dbworld` row 48's integer (5 in the
/// shipped data), held to the list's 1 to 20.
fn starting_citizens(root: &Path) -> u8 {
    let row = crate::hud::world_integer(root, 48).unwrap_or(5);
    let count = u8::try_from(row.clamp(1, u32::from(crate::setup::CITIZENS_MAX)));
    let count = count.expect("clamped to a byte");
    assert!(count >= 1, "a cap of none is never kept");
    assert!(count <= crate::setup::CITIZENS_MAX, "an entry of the list");
    count
}

/// The population limit's range and the lobby's default: `dbworld` row 26's two integers and
/// row 27's (`notes/players.md` 6); 50 to 1200 and 500 when the table lacks them.
pub(crate) fn population_range(root: &Path) -> Result<((u32, u32), u32), String> {
    use db::generated::dbworld::{RECORD_BYTES, Row};
    let bytes = database(root, "dbworld.dat")?;
    let table = db::Table::parse(&bytes, RECORD_BYTES).map_err(|e| format!("{e:?}"))?;
    let row = |n: u32| table.record(n).and_then(Row::new);
    let positive = |v: i32| u32::try_from(v).ok().filter(|v| *v > 0 && *v <= 100_000);
    let low = row(26).and_then(|r| positive(r.integer_value())).unwrap_or(50);
    let high = row(26).and_then(|r| positive(r.second_integer_value())).unwrap_or(1200).max(low);
    let default = row(27).and_then(|r| positive(r.integer_value())).unwrap_or(500);
    assert!(low <= high, "a range");
    assert!(default > 0, "a limit");
    assert!(high <= 100_000, "a limit of the lobby's order");
    Ok(((low, high), default))
}

#[cfg(test)]
mod tests {
    use crate::setup::{Kind, Setup, Slot};

    /// Choices that need no data, for rules that only read the setup.
    fn choices_without_data() -> crate::setup::Choices {
        crate::setup::Choices {
            map_types: 7,
            resources: 5,
            variants: vec![1, 2],
            population: (50, 1200),
            population_default: 500,
            citizens: 5,
        }
    }

    /// A script is a map type when one of its lines names the generator the game has.
    #[test]
    fn only_scripts_naming_a_known_generator_are_map_types() {
        assert!(super::names_generator(b"// A map\r\nUseMapGenerator\t\t\"Default\"\r\n"));
        assert!(!super::names_generator(b"UseMapGenerator \"Other\"\n"), "no such plug-in");
        assert!(!super::names_generator(b"StringTableID 27000\n"), "an include");
    }

    /// With the user's data present, a setup for a tiny map with the person and two computer
    /// players (allied on team 1), starting in the Copper Age (epoch 3) with the third
    /// resources, builds a world as set: the world and three players, each in epoch 3 with that
    /// stockpile, the allies at peace and the person at war with both, the map 84 tiles across,
    /// every player with units; and it plays with its computer players.
    #[test]
    fn a_setup_builds_its_world() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join(super::SCRIPTS).exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let choices = super::choices(&root).unwrap();
        let mut setup = Setup::new(choices.clone(), 2024);
        assert!(setup.cycle_kind(2), "a third player");
        assert_eq!(setup.settings.slots[2].kind, Kind::Computer);
        setup.settings.map_size = 0;
        setup.set_epoch_start(3);
        setup.settings.resources = 2;
        let types = super::map_types(&root);
        let continental = types.iter().position(|t| t == "Continental").unwrap();
        setup.settings.map_type = u16::try_from(continental).unwrap();
        setup.cycle_team(1, true);
        setup.cycle_team(2, true);
        assert_eq!(setup.check(), Ok(()));
        let skirmish = super::build(&root, &setup.settings, &choices).unwrap();
        assert_eq!(skirmish.map_side(), 84, "tiny maps are 42 by 2");
        assert_eq!(skirmish.players.len(), 3);
        assert!(skirmish.map.ambients > 0, "the painted terrains place ambient objects");
        let ambient_units = &skirmish.map.units[..skirmish.map.ambients];
        assert!(ambient_units.iter().all(|u| u.owner == 0), "ambient objects are the world's");
        let ambient_classes: std::collections::BTreeSet<u16> =
            ambient_units.iter().map(|u| u.class).collect();
        // Forests may place the same classes, so count beyond what the other objects place.
        let others = skirmish.map.units[skirmish.map.ambients..]
            .iter()
            .filter(|u| ambient_classes.contains(&u.class))
            .count();
        let resources = super::starting_resources(&root).unwrap()[2];
        let mut simulation = crate::sim::Sim::generated(&root, skirmish).unwrap();
        let mut world = simulation.world().unwrap();
        assert_eq!(world.player_count(), 4, "the world and three players");
        assert_eq!(world.map().side(), 84);
        let ambient_count = world
            .units()
            .iter()
            .filter(|u| u.alive && u.owner == 0 && ambient_classes.contains(&u.class))
            .count();
        assert!(ambient_count > others, "the built world holds the ambient objects");
        // The animals placed in rings keep to tiles they may enter, submerged ones read as water.
        let map = world.map();
        let stranded = world.units().iter().filter(|u| u.owner == 0).find(|u| {
            let (x, y) = u.tile();
            let class = map.tile(x, y).expect("on the map").class;
            world.kind(0, u.class).maximum_velocity > 0.0
                && !world.kind(0, u.class).passes[usize::from(class)]
        });
        assert!(stranded.is_none(), "an animal on a tile it may not enter: {stranded:?}");
        for player in 1..4u8 {
            let state = world.player(player).unwrap();
            assert_eq!(state.epoch, 3, "the starting epoch");
            assert_eq!(world.starting_epoch(player), 3);
            assert_eq!(state.stockpile[2..], resources, "the chosen resources");
            let owned = world.units().iter().filter(|u| u.alive && u.owner == player).count();
            assert!(owned > 0, "player {player} starts with units");
        }
        assert!(!world.at_war(2, 3) && !world.at_war(3, 2), "allies at peace");
        assert!(world.at_war(1, 2) && world.at_war(3, 1), "the person at war with both");
        let data = crate::sim::computer_data(&root).unwrap();
        let mut computers = crate::sim::computers((&world, &data), 1, simulation_difficulty());
        for _ in 0..200 {
            world.step_with(&mut |w| computers.step(w));
        }
        assert_eq!(world.tick(), 200, "ten seconds of play");
    }

    /// The setup for `map` (a map type's name) on a tiny map with the person and one computer
    /// player of another civilization, starting in `start` and ending in `end`; `None` without
    /// the user's data.
    fn setup_for(map: &str, (start, end): (u8, u8)) -> Option<(std::path::PathBuf, Setup)> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join(super::SCRIPTS).exists() || !root.join("game/data/db").exists() {
            return None;
        }
        let choices = super::choices(&root).unwrap();
        let mut setup = Setup::new(choices, 77);
        setup.settings.map_size = 0;
        setup.set_epoch_start(start);
        setup.settings.epoch_end = end.max(start);
        setup.settings.slots[1].civilization = 2;
        let types = super::map_types(&root);
        let at = types.iter().position(|t| t == map)?;
        setup.settings.map_type = u16::try_from(at).unwrap();
        assert_eq!(setup.check(), Ok(()));
        Some((root, setup))
    }

    /// How many of the common initial units' fixed `PlaceUnit` entries name a citizen and how
    /// many a capitol, counted from the user's script (`notes/random_maps.md` 5.13).
    fn script_counts(root: &std::path::Path) -> (usize, usize) {
        let path = root.join(super::SCRIPTS).join("Common/Common Initial Units.rmv");
        let text = std::fs::read_to_string(path).unwrap();
        let placed: Vec<&str> = text
            .lines()
            .map(str::trim_start)
            .filter(|l| l.starts_with("PlaceUnit") && !l.starts_with("PlaceUnitInRing"))
            .collect();
        let citizens = placed.iter().filter(|l| l.contains("Citizen")).count();
        let capitols = placed.iter().filter(|l| l.contains("bCapitol")).count();
        (citizens, capitols)
    }

    /// With the user's data, a random-map start gives each player the original's start units
    /// (`EERandomMap::PlaceStartingUnitsAndWalls_0066b921`) whatever its civilization and the
    /// starting epoch: the common script's one capitol (`dbobjects` "b  Capitol", not the
    /// scenario editor's invisible capitol placeholder) and the first five of its citizens, the
    /// lobby's citizens count as it stands (`dbworld` row 48); nothing else of the player's. Checked on two map
    /// types, two starting epochs and two civilizations, in the built world too.
    #[test]
    fn a_random_map_start_gives_the_original_start_units() {
        for (map, epochs) in [("Continental", (0, 13)), ("Highlands", (5, 9))] {
            let Some((root, setup)) = setup_for(map, epochs) else {
                eprintln!("no game data; skipping");
                return;
            };
            let (scripted, capitols) = script_counts(&root);
            assert_eq!(capitols, 1, "one capitol a player");
            let choices = super::choices(&root).unwrap();
            let citizens = usize::from(choices.citizens);
            assert!(scripted > citizens && citizens == 5, "the lobby's count caps the script's");
            let skirmish = super::build(&root, &setup.settings, &choices).unwrap();
            let objects = super::database(&root, "dbobjects.dat").unwrap();
            let names: [&[u8]; 3] = [b"bCapitol", b"Citizen", b"FemaleCitizen"];
            let found = world_builder::map::unit_classes(&objects, &names).unwrap();
            let [Some(capitol), Some(male), Some(female)] = found[..] else {
                panic!("the script's units are in dbobjects: {found:?}");
            };
            let table = db::Table::parse(&objects, db::generated::dbobjects::RECORD_BYTES).unwrap();
            let row = db::generated::dbobjects::Row::new(table.record(u32::from(capitol)).unwrap());
            assert_eq!(row.unwrap().object_id(), i32::from(capitol), "the capitol's own record");
            let players = skirmish.players.len();
            let mut simulation = crate::sim::Sim::generated(&root, skirmish.clone()).unwrap();
            let world = simulation.world().unwrap();
            for player in 1..=u8::try_from(players).unwrap() {
                let owned: Vec<u16> = skirmish
                    .map
                    .units
                    .iter()
                    .filter(|u| u.owner == player)
                    .map(|u| u.class)
                    .collect();
                let count = |class: u16| owned.iter().filter(|c| **c == class).count();
                assert_eq!(count(capitol), 1, "{map}: player {player}'s capitol");
                assert_eq!(count(male) + count(female), citizens, "{map}: the citizens");
                assert_eq!(owned.len(), citizens + 1, "{map}: nothing else of the player's");
                let alive = world.units().iter().filter(|u| u.alive && u.owner == player);
                let classes: Vec<u16> = alive.map(|u| u.class).collect();
                assert_eq!(classes.len(), citizens + 1, "{map}: every start unit in the world");
                assert_eq!(classes.iter().filter(|c| **c == capitol).count(), 1);
            }
        }
    }

    /// The lobby's citizen bonus is the cap on a player's starting citizens
    /// (`PlaceStartingUnitsAndWalls_0066b921` counts the script's land citizens against the
    /// player's `+0xa6c`, which `CreateGame` sets from the block's `+0x2c`): the caps follow the
    /// playing slots in order, every slot starts at `dbworld` row 48's 5, and with the user's
    /// data a chosen 2 gives that player a capitol and two citizens, the other five.
    #[test]
    fn the_citizen_bonus_caps_the_starting_citizens() {
        let mut setup = Setup::new(choices_without_data(), 1);
        setup.settings.slots[3] = Slot { kind: Kind::Computer, ..setup.settings.slots[1] };
        setup.set_citizens(3, 7);
        let seats = game::create_game::seats(&super::agreed(&setup.settings, b"a map").blocks);
        let caps: Vec<u32> = seats.seats().iter().map(|s| s.citizens).collect();
        assert_eq!(caps, [5, 5, 7], "slot 3 plays third");
        let Some((root, mut setup)) = setup_for("Continental", (0, 13)) else {
            eprintln!("no game data; skipping");
            return;
        };
        let (citizens, _) = script_counts(&root);
        assert!(citizens > 5, "a script with more citizens than the caps");
        setup.set_citizens(0, 2);
        let choices = super::choices(&root).unwrap();
        let skirmish = super::build(&root, &setup.settings, &choices).unwrap();
        let objects = super::database(&root, "dbobjects.dat").unwrap();
        let found =
            world_builder::map::unit_classes(&objects, &[b"Citizen", b"FemaleCitizen"]).unwrap();
        let count = |player: u8| {
            let owned = skirmish.map.units.iter().filter(|u| u.owner == player);
            owned.filter(|u| found.contains(&Some(u.class))).count()
        };
        assert_eq!(count(1), 2, "the capped player");
        assert_eq!(count(2), 5, "the other at the lobby's own count");
    }

    /// An observer (type 2) between two players: `CreateGame` seats it as world player 2,
    /// between the person (1) and the computer player (3); the generator places the two who
    /// play, so the computer's start units go to world player 3 and none to the observer, whose
    /// camera is the map's own. Its world player is the seat's (`setup::world_player`), and
    /// it counts among the people.
    #[test]
    fn an_observer_is_seated_with_no_start() {
        let Some((root, mut setup)) = setup_for("Continental", (0, 13)) else {
            eprintln!("no game data; skipping");
            return;
        };
        let computer = setup.settings.slots[1];
        assert_eq!(computer.kind, Kind::Computer, "the setup's second seat");
        setup.settings.slots[1] = Slot { kind: Kind::Observer, colour: 5, ..computer };
        setup.settings.slots[2] = computer;
        let choices = super::choices(&root).unwrap();
        let skirmish = super::build(&root, &setup.settings, &choices).unwrap();
        let flags: Vec<(bool, bool)> =
            skirmish.players.iter().map(|p| (p.human, p.observer)).collect();
        assert_eq!(flags, [(true, false), (true, true), (false, false)], "seated in order");
        let owns = |player: u8| skirmish.map.units.iter().filter(|u| u.owner == player).count();
        assert!(owns(1) > 0 && owns(3) > 0, "the two who play start with units");
        assert_eq!(owns(2), 0, "the observer has no start");
        assert_eq!(skirmish.cameras.len(), 3, "a camera a seat");
        assert_eq!(crate::setup::world_player(&setup.settings, 2), Some(3), "after the observer");
        assert_eq!(crate::setup::humans(&setup.settings), 0b110, "the person and the observer");
    }

    /// The setup's epochs reach the world: a skirmish from the Copper Age (3) to the Dark Age
    /// (5) starts every player in epoch 3 with the epochs below it and the start researched
    /// (`SetUpAtGameStart` 005bc173) and the highest epoch 5, so an advance stops at 5 and no
    /// later epoch is ever available; the computer players, playing a while, stay within it.
    /// Two runs give one checksum.
    #[test]
    fn the_setup_epochs_bound_the_game() {
        let run = || {
            let (root, setup) = setup_for("Continental", (3, 5))?;
            let choices = super::choices(&root).unwrap();
            let skirmish = super::build(&root, &setup.settings, &choices).unwrap();
            let mut simulation = crate::sim::Sim::generated(&root, skirmish).unwrap();
            let mut world = simulation.world().unwrap();
            let epoch = |world: &game::world::World<'_>, e: i32| {
                world.techs().iter().position(|t| t.is_epoch() && t.id == e).unwrap()
            };
            for player in 1..3u8 {
                assert_eq!(world.player(player).unwrap().epoch, 3, "the starting epoch");
                assert_eq!(world.starting_epoch(player), 3);
                assert_eq!(world.highest_epoch(player), 5, "the ending epoch");
                for e in 0..=3 {
                    let position = u16::try_from(epoch(&world, e)).unwrap();
                    assert!(world.researched(player, position), "epoch {e} replayed");
                }
                let later = world.techs()[epoch(&world, 4)];
                assert!(!world.researched(player, u16::try_from(epoch(&world, 4)).unwrap()));
                assert!(later.is_epoch(), "the next epoch's tech");
            }
            let data = crate::sim::computer_data(&root).unwrap();
            let mut computers = crate::sim::computers((&world, &data), 1, simulation_difficulty());
            for _ in 0..600 {
                world.step_with(&mut |w| computers.step(w));
            }
            let checksum = world.checksum();
            for _ in 0..4 {
                world.advance_one_epoch(1);
            }
            assert_eq!(world.player(1).unwrap().epoch, 5, "no further than the end");
            for e in 6..14 {
                let tech = world.techs()[epoch(&world, e)];
                assert!(!world.available(1, &tech), "epoch {e} never opens");
            }
            assert!(world.player(2).unwrap().epoch <= 5, "the computer player within it");
            Some(checksum)
        };
        let Some(first) = run() else {
            eprintln!("no game data; skipping");
            return;
        };
        assert_eq!(Some(first), run(), "two runs agree");
    }

    /// Every player has an interface graphic from the first tick, whatever the starting epoch:
    /// the start replays the epochs' events, and the first epoch's sets one. So the in-game
    /// form always has the pair the graphic names (`EEUIFMainGame::UpdateInterfaceSkin`
    /// 0064df36, which reads the graphic without a check and would fault on none), and it is
    /// the pair of the latest epoch reached whose event names one.
    #[test]
    fn a_game_starts_with_its_interface_graphic() {
        let mut started = 0;
        for start in [0u8, 3, 6, 9, 13] {
            let Some((root, setup)) = setup_for("Continental", (start, 13)) else {
                eprintln!("no game data; skipping");
                return;
            };
            let skins = crate::skin::Skins::load(&root);
            let epochs = crate::skin::tests::epoch_pairs(&root);
            let choices = super::choices(&root).unwrap();
            let skirmish = super::build(&root, &setup.settings, &choices).unwrap();
            let mut simulation = crate::sim::Sim::generated(&root, skirmish).unwrap();
            let world = simulation.world().unwrap();
            for player in 1..3u8 {
                let graphic = world.player(player).unwrap().interface_graphic;
                let pair = skins.graphics.get(&graphic);
                let expected = crate::skin::tests::pair_at(&epochs, i32::from(start));
                assert_eq!(pair, expected, "epoch {start}: {graphic}");
                assert!(pair.is_some(), "epoch {start}: a graphic");
                started += 1;
            }
        }
        assert_eq!(started, 10, "two players an epoch");
    }

    /// Two finished Barracks open the Stone Age, and the Town Center's panel then shows its
    /// button on its own square (dbbuttons record 938, square 17), whose click orders the
    /// research, as every later epoch's does after it. Until 2026-12-23 no epoch had a button, so
    /// a person could never advance. The panel is rebuilt as the second building counts.
    #[test]
    fn a_town_center_offers_the_next_epoch() {
        use crate::panel::{self, Press, What};
        let Some((root, setup)) = setup_for("Continental", (0, 9)) else { return };
        let choices = super::choices(&root).unwrap();
        let skirmish = super::build(&root, &setup.settings, &choices).unwrap();
        let mut simulation = crate::sim::Sim::generated(&root, skirmish).unwrap();
        let mut world = simulation.world().unwrap();
        let buttons = panel::Buttons::load(&root).unwrap();
        let texts = crate::help_text::TechTexts::load(&root);
        let town = world.units().iter().find(|u| u.alive && u.owner == 1 && u.class == 41);
        let town = *town.expect("a Town Center at the start");
        let offered = |world: &game::world::World<'_>| {
            let entries = panel::entries(world, 1, town.id, &buttons);
            let epochs = entries.iter().filter_map(|e| match e.what {
                What::Tech(t) if world.techs()[t].is_epoch() => Some((e.slot, e.button, t)),
                _ => None,
            });
            epochs.collect::<Vec<_>>()
        };
        let mut squares = crate::command_squares::Squares::default();
        let mut shown = |world: &game::world::World<'_>| {
            squares.update(world, (1, Some(town.id), &[town.id]), (None, false), &buttons)
        };
        shown(&world);
        for next in 1..=9u8 {
            assert!(offered(&world).is_empty(), "epoch {next} before its buildings");
            for barracks in 0..2u8 {
                let at = (town.x + 6.0, town.y + 6.0 * f32::from(barracks));
                world.spawn(1, 34, at.0, at.1, None).unwrap();
                assert!(shown(&world), "a building that counts marks the panel");
            }
            let epochs = offered(&world);
            let [(slot, button, tech)] = epochs[..] else { panic!("one epoch: {epochs:?}") };
            assert_eq!(world.techs()[tech].id, i32::from(next));
            assert_eq!(slot, 17, "the epochs' square");
            assert!(buttons.icon(button).is_some(), "epoch {next}'s picture");
            let name = texts.of(i32::from(next)).0;
            assert!(name > 0, "epoch {next}'s name, for its tool tip");
            let order = game::command::Action::Research { building: town.id, tech: next.into() };
            let pressed = panel::press_tech(&world, town.id, tech);
            assert!(matches!(pressed, Some(Press::Command(a)) if a == order), "its order");
            if next == 1 {
                // The order is taken: the Town Center works on the Stone Age.
                world.set_stockpile(1, [10_000; game::world::STOCKPILE_SLOTS]);
                let tick = world.tick();
                let command =
                    game::command::Command { tick, player: 1, sequence: 0, action: order };
                world.submit(command).unwrap();
                world.step();
                assert!(panel::production_progress(&world, 1, town.id).is_some(), "under way");
            }
            world.advance_one_epoch(1);
        }
        assert!(offered(&world).is_empty(), "the game's last epoch");
    }

    /// A research leaves the panel for good once queued and finished (node `+0x1d`), but for the
    /// building making it. Until 2026-12-23 it stayed, and a later tech of the class's list took
    /// its square: a researched Hand Axe covered the Iron Saw, which nobody could then research.
    #[test]
    fn a_researched_tech_leaves_its_square() {
        use crate::panel::{self, What};
        let Some((root, setup)) = setup_for("Continental", (0, 9)) else { return };
        let choices = super::choices(&root).unwrap();
        let skirmish = super::build(&root, &setup.settings, &choices).unwrap();
        let mut simulation = crate::sim::Sim::generated(&root, skirmish).unwrap();
        let mut world = simulation.world().unwrap();
        let buttons = panel::Buttons::load(&root).unwrap();
        let town = world.units().iter().find(|u| u.alive && u.owner == 1 && u.class == 41);
        let town = town.expect("a Town Center at the start").id;
        let offers = |world: &game::world::World<'_>, id: i32| {
            panel::entries(world, 1, town, &buttons)
                .iter()
                .any(|e| matches!(e.what, What::Tech(t) if world.techs()[t].id == id))
        };
        let (hand_axe, iron_saw) = (3061, 5021);
        world.set_stockpile(1, [100_000; game::world::STOCKPILE_SLOTS]);
        world.advance_one_epoch(1);
        world.advance_one_epoch(1);
        assert!(offers(&world, hand_axe), "the Copper Age's");
        let action = game::command::Action::Research { building: town, tech: hand_axe };
        let tick = world.tick();
        let command = game::command::Command { tick, player: 1, sequence: 0, action };
        world.submit(command).unwrap();
        world.step();
        assert!(offers(&world, hand_axe), "shown where it is made");
        for _ in 0..4000 {
            world.step();
        }
        assert!(!offers(&world, hand_axe), "gone once researched");
        world.advance_one_epoch(1);
        world.advance_one_epoch(1);
        assert!(offers(&world, iron_saw), "the next of the line, on the same square");
        assert!(!offers(&world, hand_axe));
    }

    /// What a tech makes says how it is pressed, not who makes it: a carrier trains its planes
    /// (until 2026-12-23 its squares began placing a building, so no person could), and a wall's
    /// gate button begins gate placement (it sent a train order the original never sends).
    #[test]
    fn carriers_train_and_walls_place_their_gates() {
        use crate::panel::{self, Aim, Press};
        let Some((root, setup)) = setup_for("Continental", (0, 13)) else { return };
        let choices = super::choices(&root).unwrap();
        let skirmish = super::build(&root, &setup.settings, &choices).unwrap();
        let mut simulation = crate::sim::Sim::generated(&root, skirmish).unwrap();
        let mut world = simulation.world().unwrap();
        for _ in 0..13 {
            world.advance_one_epoch(1);
        }
        world.set_stockpile(1, [100_000; game::world::STOCKPILE_SLOTS]);
        let (enterprise, avenger, wall, gate) = (126, 13015, 467, 3043);
        let town = world.units().iter().find(|u| u.alive && u.owner == 1 && u.class == 41);
        let town = *town.expect("a Town Center at the start");
        let carrier = world.spawn(1, enterprise, town.x + 6.0, town.y, None).unwrap();
        let wall = world.spawn(1, wall, town.x, town.y + 6.0, None).unwrap();
        let position = |world: &game::world::World<'_>, id| {
            world.techs().iter().position(|t| t.id == id).unwrap()
        };
        let pressed = panel::press_tech(&world, carrier, position(&world, avenger));
        let class = u16::try_from(world.techs()[position(&world, avenger)].object).unwrap();
        let order = game::command::Action::Train { building: carrier, class };
        assert!(matches!(pressed, Some(Press::Command(a)) if a == order), "{pressed:?}");
        let tick = world.tick();
        let command = game::command::Command { tick, player: 1, sequence: 0, action: order };
        world.submit(command).unwrap();
        for _ in 0..3 {
            world.step();
        }
        assert!(panel::production_progress(&world, 1, carrier).is_some(), "under way");
        let pressed = panel::press_tech(&world, wall, position(&world, gate));
        assert!(matches!(pressed, Some(Press::Aim(Aim::Gate { .. }))), "{pressed:?}");
    }

    fn simulation_difficulty() -> game::computer::Difficulty {
        game::computer::Difficulty::Medium
    }

    /// Every class the tech tree can make from a random map's opening units, however many steps
    /// on, has its model from the start: nothing loads one later, so the units of a building laid
    /// in play would be bars over bare ground. Walks the tree again from each loaded class.
    #[test]
    fn what_a_building_not_laid_yet_makes_has_its_model() {
        let Some((root, setup)) = setup_for("Continental", (3, 5)) else { return };
        let choices = super::choices(&root).unwrap();
        let skirmish = super::build(&root, &setup.settings, &choices).unwrap();
        let units = crate::scene::Units::generated(&root, &skirmish).unwrap();
        let tree = std::fs::read(root.join("game/data/db/dbtechtree.dat")).unwrap();
        let mut techs = vec![game::techs::Tech::default(); game::techs::TECH_COUNT_MAX];
        let count = game::techs::load(&tree, &mut techs).unwrap() as usize;
        let objects = std::fs::read(root.join("game/data/db/dbobjects.dat")).unwrap();
        let table = db::Table::parse(&objects, db::generated::dbobjects::RECORD_BYTES).unwrap();
        let row = |c: u16| table.record(u32::from(c)).and_then(db::generated::dbobjects::Row::new);
        let drawn = |c: &u16| row(*c).is_some_and(|r| r.graphic() > 0);
        let missing: std::collections::BTreeSet<u16> = techs[..count]
            .iter()
            .filter(|tech| units.by_class.keys().any(|class| tech.produced_by(*class)))
            .filter_map(|tech| u16::try_from(tech.object).ok())
            .filter(|class| *class > 0 && !units.by_class.contains_key(class))
            .filter(drawn)
            .collect();
        eprintln!("{} classes loaded, {} files", units.by_class.len(), units.files.len());
        assert!(missing.is_empty(), "made in play with no model: {missing:?}");
    }

    /// Reported in play (2026-11-28): no construction sites showed, and a granary laid in a
    /// random map was drawn as nothing, its model never loaded. A citizen of the person's lays
    /// a Granary (52, two tiles) in a Copper Age skirmish. Waiting to begin, it shows the 2x2
    /// foundation object's graphic (306, `FUN_0062c5c3`); being built, the granary's own model
    /// rises with its hit points over its maximum, with its scaffolding object (184,
    /// `scaffolding_object`) whole over it (`FillRenderRecord_00502622`); finished, the granary
    /// alone, whole.
    #[test]
    fn a_foundation_shows_its_construction_graphic_then_rises_in_its_scaffold() {
        let Some((root, setup)) = setup_for("Continental", (3, 5)) else { return };
        let choices = super::choices(&root).unwrap();
        let skirmish = super::build(&root, &setup.settings, &choices).unwrap();
        let units = crate::scene::Units::generated(&root, &skirmish).unwrap();
        let mut simulation = crate::sim::Sim::generated(&root, skirmish).unwrap();
        let mut world = simulation.world().unwrap();
        let model_of = |class: u16| units.by_class.get(&class).map(|m| m.0);
        assert!(model_of(52).is_some(), "the granary's model is loaded");
        let site_model = model_of(306).unwrap();
        let scaffold_model = model_of(184).unwrap();
        assert_eq!(units.scaffolds.get(&52), Some(&184), "the granary's scaffolding");
        let citizen =
            *world.units().iter().find(|u| u.alive && u.owner == 1 && u.class == 32).unwrap();
        let (cx, cy) = citizen.tile();
        for (dx, dy) in (3..12u32).flat_map(|r| [(r, 0), (0, r), (r, r)]) {
            if world.units().iter().any(|u| u.class == 52) {
                break;
            }
            let tile = (u16::try_from(cx + dx).unwrap(), u16::try_from(cy + dy).unwrap());
            let action = game::command::Action::Build { unit: citizen.id, class: 52, tile };
            let (tick, player) = (world.tick(), 1);
            world.submit(game::command::Command { tick, player, sequence: 0, action }).unwrap();
            world.step();
        }
        let id = world.units().iter().find(|u| u.class == 52).unwrap().id;
        let remembered = crate::scene::Remembered::new();
        let mut placed = Vec::new();
        let mut shown = |world: &game::world::World<'_>| {
            crate::scene::live(&units, world, (1, &remembered, 0), &mut placed);
            let unit = world.unit(id).unwrap();
            let at = placed.iter().position(|p| (p.x, p.y) == (unit.x, unit.y)).unwrap();
            (placed[at], placed.get(at + 1).copied())
        };
        let (site, _) = shown(&world);
        assert!(!world.unit(id).unwrap().begun, "waiting to begin");
        assert_eq!((site.model, site.height), (site_model, 1.0), "the foundation object");
        let waiting = *world.unit(id).unwrap();
        assert!(!crate::scene::waits_unseen(&waiting, 1), "its owner is shown it");
        assert!(crate::scene::waits_unseen(&waiting, 2), "nobody else is, until it begins");
        let mut rose = false;
        let mut rising = None;
        for _ in 0..3000 {
            world.step();
            let unit = *world.unit(id).unwrap();
            if !unit.foundation {
                break;
            }
            if unit.begun && !rose {
                assert!(!crate::scene::waits_unseen(&unit, 2), "begun, for all to see");
                let (building, scaffold) = shown(&world);
                let share = unit.hit_points as f32 / world.kind(1, 52).hit_points as f32;
                assert_eq!(building.height, share, "rising with its hit points");
                assert_ne!(building.model, site_model, "its own model");
                rising = Some(building.model);
                let scaffold = scaffold.unwrap();
                let graphic = world.kind(1, 184).graphic;
                let own = units.by_graphic.get(&graphic).copied().unwrap_or(scaffold_model);
                assert_eq!((scaffold.model, scaffold.height), (own, 1.0), "the scaffold, whole");
                assert_eq!(scaffold.scale, building.scale, "at the building's scale");
                rose = true;
            }
        }
        assert!(rose, "it was built");
        let (built, next) = shown(&world);
        assert!(!world.unit(id).unwrap().foundation, "finished");
        assert_eq!((Some(built.model), built.height), (rising, 1.0), "the granary, whole");
        assert!(next.is_none_or(|n| n.model != scaffold_model), "no scaffold");
    }
}
