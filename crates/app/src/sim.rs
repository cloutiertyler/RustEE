//! A running game for the live view: the scenario's world built from the user's data, stepped at
//! the simulation's fixed 50 ms tick, its units drawn where they stand, as they face, at the
//! animation frame they are on.

use game::civilization::Power;
use game::world::{PLAYER_COUNT_MAX, World};
use std::path::Path;
use world_builder::arena::Arena;
use world_builder::files::database;
use world_builder::scenario_game::{Carried, Choices, ScenarioFile};
use world_builder::tables::{NationFiles, Tables};

/// The lobby's game option check boxes that reach a generated game's world: reveal map
/// (`+0x403`), lock teams (`+0x401`) and cheat codes (`+0x404`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LobbyFlags {
    pub reveal_map: bool,
    pub lock_teams: bool,
    pub cheat_codes: bool,
}

/// Lobby teams by player slot, for the players that have one.
pub type Teams = std::collections::BTreeMap<u8, u8>;

/// Everything a running world borrows, loaded from a scenario and the user's databases.
pub struct Sim {
    /// The rules, and the storage the world borrows (`world_builder`).
    tables: Tables,
    arena: Arena,
    /// The scenario or saved game, its chunks and its header's settings
    /// (`world_builder::scenario_game`); an empty one for a generated game.
    file: ScenarioFile,
    /// A generated game's map, units and players (`crate::skirmish`), in place of a scenario's
    /// chunks.
    generated: Option<Box<crate::skirmish::Skirmish>>,
    /// The weather's setting as the game starts: 1 for a single-player game with the Weather
    /// Effects option, else 0 ([`Sim::set_weather`]).
    weather: u8,
    /// Whether the game is the scenario editor's test play (`EEUIManager+0x13c`, no network
    /// flag): the world knows it before its set-up places a unit, as the statistics record
    /// little until the first tick of one (`game::statistics::Recording`).
    editor_test: bool,
    /// The lobby's custom civilizations option (room option 12, `DAT_00918c22`): points limit
    /// a civilization purchase in play ([`Sim::set_custom_civilizations`]).
    custom_civilizations: Option<bool>,
    /// The lobby's reveal map, lock teams and cheat codes options for a generated game
    /// ([`Sim::set_lobby_flags`]); none leaves the world's own.
    lobby_flags: Option<LobbyFlags>,
    /// A scenario's synchronized generator seed: 1 alone, or what a LAN game over the
    /// original's protocol starts it from ([`Sim::set_scenario_seed`]).
    scenario_seed: u32,
    /// Whether a saved game's world is left as its file has it, without the set-up's orders and
    /// draws (`World::keep_as_saved`), to compare with the file.
    as_saved: bool,
    /// The slots people take, one bit each ([`Sim::seat_people`]).
    people: u32,
    /// A campaign scenario's carried civilization (`LoadCampaignCivilization_00675f8a`,
    /// `crate::campaign_progress::Game::carried`): the person's slot, the powers of the
    /// civilization kept for the scenario before, and the points kept with it.
    carried: Option<(u8, Vec<Power>, i32)>,
    /// The difficulty kept in the menus (`DAT_009193f0`) as a scenario started from them, and
    /// whether it is a campaign's ([`Sim::set_difficulty`]).
    chosen_difficulty: Option<(u8, bool)>,
}

/// Names a random map's players as its lobby does: a person by the name they sit at the lobby's
/// `table` with, or, alone, by the options' Player Name, or "Human" (string 0x5048) when the menu's
/// box was empty (`EEUIESPERandomMap::ProcessEvent` 005d817a); a computer player "Computer" (string 0x7621), as the original's saved games list
/// them.
pub fn name_players(
    labels: &mut Labels,
    (root, simulation): (&Path, &Sim),
    table: Option<&crate::lan_saves::Table>,
) {
    let Some(skirmish) = &simulation.generated else { return };
    let language = crate::hud::language(root);
    let computer = crate::message_box::string(language.as_deref(), crate::lobby::COMPUTER);
    let alone = if skirmish.settings.extras.unnamed {
        crate::message_box::string(language.as_deref(), crate::lobby::HUMAN)
    } else {
        crate::menus::name_box::player_name(&root.join(crate::preferences::PATH))
    };
    for (slot, player) in (1u8..).zip(&skirmish.players) {
        let seated = table.and_then(|t| t.names.get(usize::from(player.slot)));
        let name = match (player.human, table) {
            (false, _) => &computer,
            (true, Some(_)) => seated.unwrap_or(&computer),
            (true, None) => &alone,
        };
        labels.entry(slot).or_default().0.clone_from(name);
    }
    assert!(labels.len() == skirmish.players.len(), "a label a player");
    assert!(!labels.contains_key(&0), "players, not the world");
}

/// What the scenario tells the person: its players' labels, and its name with its briefing,
/// history and hints.
pub type Intro = (Labels, Story);

/// A scenario's name and its three pages: briefing, history and hints (its texts 5, 2, 1);
/// its map picture, named by its text 6 (`MapPicture`); and its briefing's media, which the
/// briefing's Movie button plays: whether its movie (text 3) is there, and the file name of its
/// sound (text 4) when that is (`briefing_media`).
#[derive(Clone, Debug, Default)]
pub struct Story {
    pub name: String,
    pub pages: [String; 3],
    pub map: Option<crate::campaign_screen::Picture>,
    pub movie: bool,
    /// The movie's file, which the Movie button plays (`crate::movies`).
    pub movie_path: Option<std::path::PathBuf>,
    pub sound: Option<String>,
}

/// The briefing's movie and sound for the scenario at `path` whose texts 3 and 4 are `movie`
/// and `sound`: as `OpenMovieFile_005d6a51` and `OpenSoundFile_005d6b70` open them,
/// `Movies\` + the stem + ".bik" and `Sounds\` + the stem + ".mp3" (the strings at 008ac704
/// and 008aa3d8). The port looks for the movie in the game's `Movies` folder and for the sound
/// as the triggers' voices are found (`crate::voices::find`: the campaign's `sounds` beside the
/// scenario's folder, under the archive's prefix, else `game/data/sounds`). Waterloo has no
/// movie ("<NONE>") and the sound "British11_Introduction", the campaign's
/// `een1ve1s_british11_introduction.mp3`.
fn briefing_media(
    root: &Path,
    path: &str,
    (movie, sound): (&str, &str),
) -> (Option<std::path::PathBuf>, Option<String>) {
    let stem = |text: &str| {
        let trimmed = text.trim().to_owned();
        (!trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("<none>")).then_some(trimmed)
    };
    let movies = root.join("game/installed/Empire Earth/Data/Movies");
    let movie_path = stem(movie).and_then(|m| crate::voices::find(&movies, &format!("{m}.bik")));
    let scenario = Path::new(path);
    let campaign = scenario.parent().and_then(Path::parent).map(|c| c.join("sounds"));
    let folders: Vec<std::path::PathBuf> =
        campaign.into_iter().chain([root.join("game/data/sounds")]).collect();
    let sound = stem(sound)
        .map(|s| format!("{s}.mp3"))
        .filter(|name| folders.iter().any(|folder| crate::voices::find(folder, name).is_some()));
    assert!(sound.as_ref().is_none_or(|s| s.ends_with(".mp3")), "a sound file's name");
    assert!(movie_path.is_none() || stem(movie).is_some(), "a movie named");
    (movie_path, sound)
}

/// The briefing's map picture for the scenario at `path` whose text 6 is `stem`: as
/// `OpenScenarioFile_005d6978` opens it, `Scenarios\` + the stem + ".jpg", else ".tga" (the
/// strings at 008ac70c and 008b08e4), a campaign's with the archive's prefix as the game
/// starts it (`DAT_00913ab8` + the name, `FUN_0054222d` copying the seven texts); the port
/// looks beside the scenario for the stem with or without a prefix, ignoring case, and reads
/// JPEGs (`texture::jpeg`) and plain TGAs (`texture::parse_tga`). Waterloo's is "British_11",
/// `een1ve1s_british_11.jpg`.
fn map_picture(path: &str, stem: &str) -> Option<crate::campaign_screen::Picture> {
    let stem = stem.trim().to_lowercase();
    if stem.is_empty() || stem == "<none>" {
        return None;
    }
    let folder = Path::new(path).parent()?;
    let mut entries: Vec<_> = std::fs::read_dir(folder).ok()?.flatten().map(|e| e.path()).collect();
    entries.sort();
    let picture = ["jpg", "tga"].into_iter().find_map(|extension| {
        let wanted = format!("{stem}.{extension}");
        let prefixed = format!("_{wanted}");
        let found = entries.iter().find(|p| {
            let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase());
            name.is_some_and(|n| n == wanted || n.ends_with(&prefixed))
        })?;
        let bytes = std::fs::read(found).ok()?;
        if extension == "jpg" {
            crate::campaign_screen::Picture::decode(&bytes).ok()
        } else {
            crate::campaign_screen::Picture::decode_tga(&bytes).ok()
        }
    })?;
    assert!(picture.width > 0 && picture.height > 0, "a picture");
    assert!(!stem.is_empty(), "named");
    Some(picture)
}

/// Each player's name and civilization as the scenario gives them, by slot.
pub type Labels = std::collections::BTreeMap<u8, (String, String)>;

impl Sim {
    /// Each player's civilization powers, the carried civilization in place of the person's.
    fn civilization_powers(&self) -> Vec<(u8, Vec<Power>)> {
        self.file.civilizations(&self.tables, self.carried())
    }

    /// The carried civilization, lent.
    fn carried(&self) -> Option<Carried<'_>> {
        self.carried.as_ref().map(|(slot, powers, points)| Carried {
            slot: *slot,
            powers,
            points: *points,
        })
    }

    /// Carries a campaign's civilization into this scenario (`LoadCampaignCivilization_00675f8a`):
    /// the person in `slot` plays with the powers of the civilization file `file` in place of
    /// the scenario's, and starts with `points` more civilization points. A file that does not
    /// read is refused, and the scenario's civilization stands.
    pub fn carry_civilization(&mut self, slot: u8, file: &[u8], points: i32) -> Result<(), String> {
        let parsed = game::civilization::Civilization::parse(file)
            .map_err(|e| format!("the carried civilization: {e:?}"))?;
        let powers: Vec<Power> = parsed.powers().take(game::civilization::POWERS_MAX).collect();
        assert!(slot != 0 && usize::from(slot) < PLAYER_COUNT_MAX, "a player, not the world");
        self.carried = Some((slot, powers, points));
        assert!(self.carried.as_ref().is_some_and(|c| c.1.len() <= game::civilization::POWERS_MAX));
        Ok(())
    }

    /// The game's starting resources by stockpile slot 2 to 6 (`GetStartingResources_00526bc1`
    /// of `DAT_009187fc`): the preset the setting names, none when it names none.
    pub fn starting_resources(&self, root: &Path) -> [i32; 5] {
        let table = database(root, "dbstartingresources.dat").unwrap_or_default();
        let wanted = self.file.resources;
        let found = game::agreed::preset(&table, wanted).ok().filter(|(_, count)| wanted < *count);
        let chosen = found.map_or([0; 5], |(amounts, _)| amounts);
        assert!(chosen.iter().all(|v| *v >= 0), "amounts are not negative");
        assert!(found.is_some() || chosen == [0; 5], "none when no preset");
        chosen
    }

    /// Each player's civilization as a civilization file (its name and its powers' codes), by
    /// slot: what a won campaign scenario keeps of the person's (`crate::campaign_progress`;
    /// the original saves the local player's `EECivilization` there).
    pub fn civilization_files(&self) -> std::collections::BTreeMap<u8, Vec<u8>> {
        let labels = self.player_labels();
        let mut files = std::collections::BTreeMap::new();
        for (slot, powers) in self.civilization_powers() {
            let name = labels.get(&slot).map_or("", |l| l.1.as_str());
            let codes: Vec<u16> = powers
                .iter()
                .map(|p| game::civilization_record::pack(p.category, p.slot))
                .collect();
            files
                .insert(slot, crate::campaign_progress::civilization_file(name.as_bytes(), &codes));
        }
        assert!(files.len() <= PLAYER_COUNT_MAX, "a file a player at most");
        assert!(!files.contains_key(&0), "players, not the world");
        files
    }

    /// The scenario's players' names and civilizations, by slot (empty where it sets none).
    pub fn player_labels(&self) -> Labels {
        let mut labels = Labels::new();
        if let Some(skirmish) = &self.generated {
            for (slot, player) in (1u8..).zip(&skirmish.players) {
                labels.insert(slot, (String::new(), player.civilization.clone()));
            }
            assert!(labels.len() == skirmish.players.len(), "a label a player");
            assert!(labels.keys().all(|s| *s >= 1), "players, not the world");
            return labels;
        }
        let mut found = |p: scenario::players::Player<'_>| {
            if let Ok(slot) = u8::try_from(p.index) {
                let text = |b: &[u8]| String::from_utf8_lossy(b).trim_end_matches('\0').to_string();
                labels.insert(slot, (text(p.name), text(p.civilization)));
            }
        };
        let _ = scenario::players::read(&self.file.players_chunk, &mut found, &mut |_| {});
        assert!(labels.len() <= PLAYER_COUNT_MAX, "a label per slot at most");
        assert!(labels.keys().all(|s| usize::from(*s) < PLAYER_COUNT_MAX), "slots");
        assert!(
            labels.values().all(|(n, c)| !n.ends_with('\0') && !c.ends_with('\0')),
            "no padding"
        );
        labels
    }

    /// The lobby team of each player that has one, by slot (`EEGameState`'s block `+0x28`,
    /// which the game's record copies to `+0x328`): a generated game's from its set-up, a
    /// file's from its header **[likely: seated blocks take the slots in order]**.
    pub fn player_teams(&self) -> Teams {
        let teams: Vec<u8> = match &self.generated {
            Some(skirmish) => skirmish.players.iter().map(|p| p.team).collect(),
            None => self.file.teams.to_vec(),
        };
        let found: Teams = (1u8..).zip(teams).filter(|t| t.1 != 0).collect();
        assert!(found.len() <= PLAYER_COUNT_MAX, "a team per slot at most");
        assert!(found.keys().all(|s| *s >= 1), "players, not the world");
        found
    }

    /// A generated game's map, set-up and players (`crate::skirmish`); none for a scenario.
    pub fn skirmish(&self) -> Option<&crate::skirmish::Skirmish> {
        let skirmish = self.generated.as_deref();
        assert!(skirmish.is_none_or(|s| !s.map.terrains.is_empty()), "a map with tiles");
        assert!(skirmish.is_none_or(|s| s.map.shown.len() == s.map.terrains.len()));
        skirmish
    }

    /// The generated map's `MapCharacteristics` for the computer players (bit 0 an island map),
    /// or the word a file's map keeps (`+0x181730`), which a saved random map has from its
    /// script. What a file's word holds beyond the script's small flags, nothing reads.
    pub fn map_characteristics(&self) -> u32 {
        let of_file = || {
            let map = scenario::map::Map::parse(&self.file.map_chunk);
            map.map_or(0, |map| map.word_181730 & 0xffff)
        };
        let characteristics =
            self.generated.as_ref().map_or_else(of_file, |s| s.map.characteristics);
        assert!(characteristics < 1 << 16, "the script's small flags");
        characteristics
    }

    /// The weather's setting as the world starts (`EEWorld` 0052eec4 →
    /// `EEEnvironmentManager::SetEnabled`): on only for a single-player game whose Weather
    /// Effects option is set; a lockstep game never has it, as no peer can know another's
    /// option.
    pub fn set_weather(&mut self, single_player: bool, option: bool) {
        self.weather = u8::from(single_player && option);
        assert!(self.weather <= 1, "a flag");
        assert!(single_player || self.weather == 0, "never over the network");
    }

    /// The starting-resources preset the computer players play by
    /// (`game::computer::Computers::set_resources`): a generated game's, or the file's
    /// (`world_builder::scenario_game::ScenarioFile::computers_resources`).
    pub fn resources_preset(&self) -> Option<u32> {
        let generated = self.generated.as_ref().map(|s| s.terms.resources);
        let preset = generated.or_else(|| self.file.computers_resources());
        assert!(preset.is_some() || self.generated.is_none(), "a generated game has one");
        assert!(generated.is_none() || preset == generated, "its own");
        preset
    }

    /// Whether the game is one of a file whose header locks the speed (`DAT_00918812`, which
    /// the keypad tests, 0064a2a3); a generated game's lock is the lobby's.
    pub fn file_locks_speed(&self) -> Option<bool> {
        let locked = self.generated.is_none().then_some(self.file.boxes.lock_speed);
        assert_eq!(locked.is_none(), self.generated.is_some(), "a file's only");
        locked
    }

    /// Takes the difficulty kept in the menus (`DAT_009193f0`, 0 to 2) for a scenario started
    /// from them, before [`Sim::world`] builds it: its triggers' difficulty tests compare it
    /// (`EESMCondition::Evaluate`, 005aac26), and a campaign's combat handicap goes by it too
    /// (`CreateGame_0052599b`, 00525f92).
    pub fn set_difficulty(&mut self, chosen: u8, campaign: bool) {
        assert!(chosen < crate::setup::DIFFICULTIES, "easy, medium or hard");
        assert!(self.generated.is_none(), "a generated game has its setup's");
        self.chosen_difficulty = Some((chosen, campaign));
    }

    /// The game's difficulty, which its computer players play at: the setup's for a generated
    /// game, the menus' for a scenario started from them, else medium, which the triggers
    /// of a file with none chosen compare too (`main::trigger_level`). A file's computer players each play at their own record's
    /// (`World::computer_level`).
    pub fn difficulty(&self) -> game::computer::Difficulty {
        use game::computer::Difficulty;
        assert!(self.generated.is_none() || self.chosen_difficulty.is_none(), "one source");
        let chosen = match self.chosen_difficulty {
            Some((0, _)) => Difficulty::Easy,
            Some((2, _)) => Difficulty::Hard,
            _ => Difficulty::Medium,
        };
        assert!(self.chosen_difficulty.is_some() || chosen == Difficulty::Medium, "none chosen");
        self.generated.as_ref().map_or(chosen, |s| s.terms.difficulty)
    }

    /// Where the camera opens for `player` on a generated map (`crate::camera_start`); `None`
    /// on a scenario's, whose file says.
    pub fn camera_start(&self, player: u8) -> Option<crate::camera_start::Start> {
        let skirmish = self.generated.as_ref()?;
        assert_eq!(skirmish.cameras.len(), skirmish.players.len(), "a start a player");
        crate::camera_start::of_generated(&skirmish.cameras, player)
    }

    /// A generated game's simulation, the computer players' data and its labels; the story is
    /// the map type's name alone.
    pub fn for_random(
        root: &Path,
        skirmish: crate::skirmish::Skirmish,
    ) -> Result<(Option<Sim>, Option<ComputerData>, Intro), String> {
        let story = Story { name: skirmish.name.clone(), ..Story::default() };
        let simulation = Sim::generated(root, skirmish)?;
        let mut data = computer_data(root)?;
        // A random-map game: the computer players pick their nations (0043d3ab).
        data.2 = Some(NationFiles::of(&simulation.tables));
        let labels = simulation.player_labels();
        assert!(labels.len() >= 2, "two players at least");
        assert!(story.pages.iter().all(String::is_empty), "no briefing");
        assert!(simulation.generated.is_some(), "a generated game");
        Ok((Some(simulation), Some(data), (labels, story)))
    }

    /// The scenario's simulation and the computer players' data, when a scenario was drawn.
    pub fn for_scenario(
        root: &Path,
        path: Option<&str>,
    ) -> Result<(Option<Sim>, Option<ComputerData>, Intro), String> {
        let Some(path) = path else {
            return Ok((None, None, (Labels::new(), Story::default())));
        };
        let simulation = Sim::from_path(root, path)?;
        let data = computer_data(root)?;
        assert!(!simulation.file.players_chunk.is_empty(), "a scenario with players");
        let labels = simulation.player_labels();
        assert!(labels.len() <= PLAYER_COUNT_MAX, "a label per slot at most");
        // The scenario's briefing, the sixth of its texts (index 5: its introduction and
        // objectives, told apart by content; index 1 holds the hints).
        let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        let header = scenario::Scenario::parse(&bytes).map_err(|e| format!("{e:?}"))?.header;
        let text = |b: &[u8]| String::from_utf8_lossy(b).trim_end_matches('\0').to_string();
        let story = Story {
            // The header keeps the file's name; the title shows it without its extension.
            name: text(header.name).trim_end_matches(".scn").to_string(),
            pages: [text(header.texts[5]), text(header.texts[2]), text(header.texts[1])],
            map: map_picture(path, &text(header.texts[6])),
            movie: false,
            movie_path: None,
            sound: None,
        };
        let (movie_path, sound) =
            briefing_media(root, path, (&text(header.texts[3]), &text(header.texts[4])));
        let story = Story { movie: movie_path.is_some(), movie_path, sound, ..story };
        assert!(story.pages.iter().all(|p| !p.ends_with('\0')), "no padding");
        assert!(!story.name.ends_with(".scn"), "the extension trimmed");
        assert!(header.texts[5].len() <= bytes.len(), "read from the file");
        Ok((Some(simulation), Some(data), (labels, story)))
    }

    /// [`Sim::load`] from the scenario file at `path`.
    pub fn from_path(root: &Path, path: &str) -> Result<Sim, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        assert!(!path.is_empty(), "a path was given");
        let mut simulation = Sim::load(root, &bytes)?;
        simulation.file.scenario_file = game::original::is_scenario_file(path);
        Ok(simulation)
    }

    /// Loads the rules and the scenario's map, units and settings.
    pub fn load(root: &Path, scenario_bytes: &[u8]) -> Result<Sim, String> {
        let file = ScenarioFile::read(root, scenario_bytes)?;
        let made = Sim::empty(root, file)?;
        assert!(made.generated.is_none(), "a scenario's game");
        assert!(!made.file.map_chunk.is_empty(), "a map to load");
        Ok(made)
    }

    /// A generated game's simulation (`crate::skirmish`): the rules by the terms' variant, and
    /// the generated map and players. The world takes the rest from the terms as it starts
    /// (`game::agreed`).
    pub fn generated(root: &Path, skirmish: crate::skirmish::Skirmish) -> Result<Sim, String> {
        let file = ScenarioFile::none(skirmish.map_side(), skirmish.terms.damage_factor);
        let mut made = Sim::empty(root, file)?;
        made.generated = Some(Box::new(skirmish));
        assert!(made.file.map_chunk.is_empty(), "no scenario");
        assert!(made.generated.is_some(), "a generated game");
        Ok(made)
    }

    /// The rules from the user's files, the file's calamity damage among them, and storage for
    /// its map.
    fn empty(root: &Path, file: ScenarioFile) -> Result<Sim, String> {
        let side = file.side;
        let made = Sim {
            tables: Tables::load(root, file.damage_factor)?,
            arena: Arena::new(side),
            file,
            generated: None,
            weather: 0,
            editor_test: false,
            custom_civilizations: None,
            lobby_flags: None,
            carried: None,
            chosen_difficulty: None,
            scenario_seed: 1,
            as_saved: false,
            people: 0,
        };
        assert!(made.arena.fits(side), "storage for the map");
        assert!(made.generated.is_none() && made.file.saved.is_none(), "no game yet");
        Ok(made)
    }

    /// The map points of `player`'s events in a saved game (`game::original::player_events`),
    /// for the person's Space key; none for a generated game or a fresh scenario.
    pub fn saved_events(&self, player: u8) -> Vec<(i32, i32)> {
        if self.file.saved.is_none() {
            return Vec::new();
        }
        let events = game::original::player_events(&self.file.players_chunk, player);
        let points: Vec<(i32, i32)> = events.into_iter().flatten().collect();
        assert!(self.generated.is_none(), "a scenario's file");
        points
    }

    /// Seeds a scenario's synchronized generator, before [`Sim::world`] builds it: a LAN game
    /// over the original's protocol starts it from the file's multiplayer chunk, else from the
    /// host's 0x5d (`won::game::Started::scenario_start`, `notes/parity.md` 7.9).
    pub fn set_scenario_seed(&mut self, seed: u32) {
        assert!(self.generated.is_none(), "a scenario's world");
        self.scenario_seed = seed;
        assert_eq!(self.scenario_seed, seed, "set");
    }

    /// Leaves a saved game's world as its file has it (`World::keep_as_saved`), for a
    /// comparison with the file.
    #[cfg(test)]
    pub fn keep_as_saved(&mut self) {
        assert!(self.generated.is_none(), "a scenario's world");
        self.as_saved = true;
    }

    /// Seats `people`, one bit a slot, before [`Sim::world`] builds a scenario's world: a computer
    /// player of the file's in one of them is replaced by a human one as it loads
    /// (`game::world::World::seat_people`).
    pub fn seat_people(&mut self, people: u32) {
        assert_eq!(people & 1, 0, "the world is nobody's");
        assert_ne!(people, 0, "someone plays in person");
        self.people = people;
    }

    /// A saved game's doppelgangers (`game::remembered_saves`), every tile's in the file's
    /// order, for the memory to take up once the world is built; none for a fresh scenario.
    pub fn saved_doppelgangers(&self) -> Vec<scenario::map_fields::Doppelganger> {
        let mut records = Vec::new();
        if self.file.saved.is_none() {
            return records;
        }
        if let Ok(map) = scenario::map::Map::parse(&self.file.map_chunk) {
            scenario::map_fields::doppelgangers(&map, &mut |_, _, record| records.push(record));
        }
        assert!(self.generated.is_none(), "a scenario's file");
        records
    }

    /// `player`'s selection and saved groups in a saved game (`crate::control_groups`); none
    /// for a generated game or a fresh scenario.
    pub fn saved_groups(&self, player: u8) -> Option<crate::control_groups::Groups> {
        self.file.saved.as_ref()?;
        let groups = crate::control_groups::read(&self.file.players_chunk, player);
        assert!(self.generated.is_none(), "a scenario's file");
        assert!(groups.as_ref().is_none_or(|g| g.player == player), "the player's");
        groups
    }

    /// Whether `player`'s civilization builder was open in a saved game (`+0xb45`) and its
    /// purchase done with (`+0xb46`), as `EEPlayer::Load` (005575f3, step 24) reads them; neither
    /// for a generated game or a fresh scenario.
    pub fn saved_purchase(&self, player: u8) -> [u8; 2] {
        let none = [0; 2];
        if self.file.saved.is_none() {
            return none;
        }
        let read = scenario::players_fields::read(&self.file.players_chunk).ok();
        let record = read.and_then(|r| r.players.iter().nth(usize::from(player)));
        let flags = record.map_or(none, |p| [p.player.bytes[1], p.player.bytes[2]]);
        assert!(self.generated.is_none(), "a scenario's file");
        flags.map(|flag| u8::from(flag != 0))
    }

    /// Marks the game as the editor's test play (`--from-editor`), before [`Sim::world`] builds
    /// it.
    pub fn set_editor_test_play(&mut self, editor_test: bool) {
        self.editor_test = editor_test;
        assert_eq!(self.editor_test, editor_test, "set");
    }

    /// Sets the lobby's custom civilizations option (`--custom-civilizations`), before
    /// [`Sim::world`] builds a generated game: points then limit a civilization bought in play.
    /// A file's game takes its header's (`world_builder::scenario_game::FileBoxes`).
    pub fn set_custom_civilizations(&mut self, custom: bool) {
        self.custom_civilizations = Some(custom);
        assert_eq!(self.custom_civilizations, Some(custom), "set");
    }

    /// Sets the lobby's reveal map, lock teams and cheat codes options, before [`Sim::world`]
    /// builds a generated game; a scenario or saved game takes its header's, as the original's
    /// does (0052599b).
    pub fn set_lobby_flags(&mut self, flags: LobbyFlags) {
        self.lobby_flags = Some(flags);
        assert_eq!(self.lobby_flags, Some(flags), "set");
    }

    /// Sets all the lobby's option boxes that reach the world, by
    /// [`crate::lobby_messages::Check`]'s index: a setup screen's or a room's.
    pub fn set_lobby_checks(&mut self, checks: [bool; crate::lobby_messages::CHECK_COUNT]) {
        use crate::lobby_messages::Check;
        self.set_custom_civilizations(checks[Check::TeamIslands.index()]);
        self.set_lobby_flags(LobbyFlags {
            reveal_map: checks[Check::RevealMap.index()],
            lock_teams: checks[Check::LockTeams.index()],
            cheat_codes: checks[Check::CheatCodes.index()],
        });
        assert!(self.lobby_flags.is_some(), "set");
    }

    /// Replaces the scenario's map and players chunks with `map` and `players` (the scenario
    /// editor's state, `crate::editor`), keeping the rules; refused when the map's sides differ
    /// from the map the storage was made for.
    pub fn replace_chunks(&mut self, map: &[u8], players: &[u8]) -> Result<(), String> {
        let source = scenario::map::Map::parse(map).map_err(|e| format!("map: {e:?}"))?;
        let side = source.side_a + source.side_b;
        if self.generated.is_some() || !self.arena.fits(side) {
            return Err(format!("a map of side {side} needs other storage"));
        }
        self.file.map_chunk = map.to_vec();
        self.file.players_chunk = players.to_vec();
        assert!(!self.file.map_chunk.is_empty(), "a map to load");
        assert!(self.file.saved.is_none(), "a scenario, not a saved game");
        Ok(())
    }

    /// The world at the scenario's start, with its units, every player at war with the others.
    pub fn world(&mut self) -> Result<Box<World<'_>>, String> {
        assert!(self.generated.is_some() || !self.file.map_chunk.is_empty(), "a game to build");
        assert!(self.generated.is_none() || self.file.map_chunk.is_empty(), "one source, not two");
        if self.generated.is_some() { self.generated_world() } else { self.scenario_world() }
    }

    /// Treats the scenario as a saved game in the original's format (`file`, the same file it
    /// was loaded from): [`Sim::world`] then resumes it where it was saved, with its clock, its
    /// units' ids, places and health, its players' state and its world settings
    /// (`game::original::load`), rather than starting it from the beginning.
    pub fn resume_saved_game(&mut self, file: &[u8]) -> Result<(), String> {
        assert!(self.generated.is_none(), "a scenario's file, not a generated game");
        self.file.resume(file)
    }

    /// The scenario's world (`Sim::world`), started as every peer starts one
    /// (`world_builder::scenario_game`).
    fn scenario_world(&mut self) -> Result<Box<World<'_>>, String> {
        let choices = Choices {
            seed: self.scenario_seed,
            people: self.people,
            editor_test: self.editor_test,
            weather: self.weather,
            carried: self.carried.as_ref().map(|(slot, powers, points)| Carried {
                slot: *slot,
                powers,
                points: *points,
            }),
            as_saved: self.as_saved,
            campaign_difficulty: self
                .chosen_difficulty
                .filter(|(_, campaign)| *campaign)
                .map(|(chosen, _)| u32::from(chosen)),
        };
        world_builder::scenario_game::world((&self.tables, &mut self.arena), &self.file, choices)
    }
}

impl Sim {
    /// The generated game's world (`crate::skirmish`), started as every agreed game is
    /// (`world_builder::agreed_game`), with the civilizations the port's own setup gave its
    /// players and the lobby's boxes as last set.
    fn generated_world(&mut self) -> Result<Box<World<'_>>, String> {
        let skirmish = self.generated.as_deref().ok_or("no generated game")?;
        let chosen: Vec<(u8, Vec<u16>)> = (1u8..)
            .zip(&skirmish.players)
            .filter_map(|(slot, p)| Some((slot, self.tables.civilization(&p.civilization)?)))
            .collect();
        let civilizations: Vec<(u8, &[u16])> =
            chosen.iter().map(|(slot, codes)| (*slot, codes.as_slice())).collect();
        let mut terms = skirmish.terms;
        if let Some(flags) = self.lobby_flags {
            terms.reveal_map = flags.reveal_map;
            terms.lock_teams = flags.lock_teams;
            terms.cheat_codes = flags.cheat_codes;
        }
        terms.custom_civilizations =
            self.custom_civilizations.unwrap_or(terms.custom_civilizations);
        let extra = world_builder::agreed_game::Extra {
            editor_test: self.editor_test,
            civilizations: &civilizations,
        };
        let sources = (&self.tables, &mut self.arena);
        let mut world = world_builder::agreed_game::world(sources, (&terms, &skirmish.map), extra)?;
        world.set_weather(self.weather);
        assert_eq!(world.player_count(), skirmish.slot_count(), "the world and a slot each");
        assert_eq!(world.tick(), 0, "before the first tick");
        Ok(world)
    }
}

/// What the computer players need: their behaviour attributes (`dbcpbehavior`) and the classes
/// they build with.
/// A random-map game adds the nations' civilization files, from which each computer player
/// picks one on its first think (`game::computer::nations`).
pub type ComputerData = (
    Box<[game::computer::Attribute; game::computer::ATTRIBUTE_COUNT]>,
    game::computer::Roster,
    Option<NationFiles>,
);

/// Loads the computer players' attributes and roster.
pub fn computer_data(root: &Path) -> Result<ComputerData, String> {
    let attributes = world_builder::tables::attributes(root)?;
    let roster = game::computer::Roster::named(&database(root, "dbobjects.dat")?)?;
    assert!(roster.citizen != roster.town_center);
    Ok((attributes, roster, None))
}

/// The slot the person plays unless they choose another; computer players take the others.
pub const PERSON: u8 = 1;

/// Computer players for every slot of `world` but the world's own and the person's, at
/// `difficulty` (tests; the game uses [`computers_for`]).
#[cfg(test)]
pub fn computers<'a>(
    pair: (&World<'_>, &'a ComputerData),
    person: u8,
    difficulty: game::computer::Difficulty,
) -> game::computer::Computers<'a> {
    assert!(person > 0 && u32::from(person) < 32, "a player slot");
    assert!(person < pair.0.player_count(), "the person's slot is the world's");
    computers_for(pair, 1 << person, difficulty)
}

/// Computer players for the slots of `world` that take one (`World::computer_slots`: the
/// players in use, and of a scenario or save only its computer players, as the original's
/// set-up and start run an AI only for a player that has one) but the people's (`humans`, one
/// bit each: in a game over the network, every human seat's), at `difficulty`. A file's slot
/// of the human kind that no person plays takes none: the original leaves it an
/// `EEHumanPlayer` with no AI.
pub fn computers_for<'a>(
    (world, (attributes, roster, nations)): (&World<'_>, &'a ComputerData),
    humans: u32,
    difficulty: game::computer::Difficulty,
) -> game::computer::Computers<'a> {
    assert_eq!(humans & 1, 0, "the world is nobody's");
    // With nobody playing (`crate::endurance`), the person's seat takes a computer player too.
    let seats = if humans == 0 { every_player(world) } else { world.computer_slots() };
    let mask = every_player(world) & seats & !humans;
    let mut made = game::computer::Computers::new(world, mask, attributes, *roster, difficulty);
    if let Some(nations) = nations {
        made.set_nations(nations.nations());
    }
    assert!(roster.citizen != roster.town_center, "a roster from the data");
    made
}

/// Every player slot but the world's (slot 0), as a computer-player mask.
pub fn every_player(world: &World<'_>) -> u32 {
    assert!(usize::from(world.player_count()) <= PLAYER_COUNT_MAX, "a mask holds every slot");
    let mask = ((1u32 << world.player_count()) - 1) & !1;
    assert!(mask >> world.player_count() == 0, "only slots the world has");
    assert_eq!(mask & 1, 0, "the world is nobody's computer player");
    mask
}

/// Ticks the most one frame may run, so a slow frame cannot fall further and further behind.
pub const TICKS_PER_FRAME_MAX: u32 = 4;

/// Runs `world` up to the tick real time has reached after `elapsed` (50 ms a tick), at most
/// [`TICKS_PER_FRAME_MAX`] ticks, with `players` (the computer players and the scenario's
/// triggers, `lockstep::Scenario`) running inside each.
#[cfg(test)]
pub fn advance(
    world: &mut World<'_>,
    players: &mut dyn lockstep::Players,
    elapsed: std::time::Duration,
    tape: &mut crate::tape::Tape,
) -> Result<(), String> {
    advance_within(world, players, (elapsed, TICKS_PER_FRAME_MAX), tape)
}

/// The physics ticks the original's thread runs at most each time its timer wakes it
/// (`RTSPhysics::Main` 005532fb), so a game behind real time catches up at twice its speed.
pub const TICKS_PER_WAKE: u32 = 2;

/// The most ticks the frame that took the game from `before` to `elapsed` may run: two for each
/// timer interval (`floor(1000 / rate)` ms, 00553663) that passed, within
/// [`TICKS_PER_FRAME_MAX`]. The ticks owed past that wait for later frames; none is dropped, as
/// the original's communications ticks wait in their queue.
pub fn ticks_within(rate: u32, before: std::time::Duration, elapsed: std::time::Duration) -> u32 {
    assert!(rate > 0, "a rate");
    let interval = u128::from((1000 / rate).max(1));
    let wakes = (elapsed.as_millis() / interval).saturating_sub(before.as_millis() / interval);
    let ticks = wakes.saturating_mul(u128::from(TICKS_PER_WAKE)).min(TICKS_PER_FRAME_MAX.into());
    assert!(ticks % u128::from(TICKS_PER_WAKE) == 0, "whole wakes");
    u32::try_from(ticks).expect("at most a frame's")
}

/// [`advance`] running at most `limit` ticks, and none after one that left the person's seat
/// something to send (`World::awaits_sending`: a granary's replant). The frame sends it when its
/// ticks are done, so ending them there runs it before the next tick however many ticks a frame
/// runs; the ticks still owed wait for the next frame, as ticks past the limit do.
pub fn advance_within(
    world: &mut World<'_>,
    players: &mut dyn lockstep::Players,
    (elapsed, limit): (std::time::Duration, u32),
    tape: &mut crate::tape::Tape,
) -> Result<(), String> {
    // Ticks are due at the world's rate in real time (20 a second); the game speed is in how
    // much game time each covers (`game::speed`), never in how many run.
    let rate = world.time_step().rate;
    let due = match tape {
        crate::tape::Tape::Play(playback) => playback.due(world.tick(), (elapsed, rate)),
        _ => u32::try_from(elapsed.as_millis() * u128::from(rate) / 1000).unwrap_or(u32::MAX),
    };
    assert!(world.player_count() >= 1, "the world's slot at least");
    let before = world.tick();
    // Taken once: a seek that ends inside the frame leaves the bound it began with.
    let most = tape.frame_ticks_max();
    for _ in 0..limit.min(most) {
        if world.tick() >= due {
            break;
        }
        // The world steps with the computer players and the triggers inside the tick, before
        // its victory check, as lockstep peers and replays run them.
        match tape {
            crate::tape::Tape::Play(playback) => {
                if !playback.step(world, players) {
                    break;
                }
                let played = (world.tick() - playback.first_tick()) as usize;
                assert_eq!(playback.progress().0, played, "a turn a tick");
            }
            crate::tape::Tape::Off | crate::tape::Tape::Record(_) => {
                if let crate::tape::Tape::Record(recorder) = tape {
                    recorder.turn(world)?;
                }
                let stepping = world.tick();
                world.step_with(&mut |w| players.think(w));
                assert_eq!(world.tick(), stepping + 1, "a step is a tick");
                // The checksum is a fold over the whole world, so it is computed only when a
                // recording keeps it; nothing else reads it here.
                if let crate::tape::Tape::Record(recorder) = tape {
                    recorder.agreed(players.checksum(world))?;
                    let ticks = world.tick() - recorder.first_tick();
                    assert_eq!(recorder.turns(), ticks, "a turn a tick");
                }
            }
        }
        if world.awaits_sending() {
            break;
        }
    }
    assert!(world.tick() - before <= most, "bounded work a frame");
    assert!(world.tick() <= due.max(before), "never ahead of real time");
    Ok(())
}

/// Where the person's units are: the mean position of `player`'s living units; `None` when they
/// have none.
#[cfg(test)]
fn centre_of(world: &World<'_>, player: u8) -> Option<(f32, f32)> {
    let own: Vec<(f32, f32)> =
        world.units().iter().filter(|u| u.alive && u.owner == player).map(|u| (u.x, u.y)).collect();
    if own.is_empty() {
        return None;
    }
    #[allow(clippy::cast_precision_loss, reason = "unit counts are small")]
    let count = own.len() as f32;
    assert!(count > 0.0, "a mean of at least one unit");
    let centre = (
        own.iter().map(|p| p.0).sum::<f32>() / count,
        own.iter().map(|p| p.1).sum::<f32>() / count,
    );
    assert!(centre.0.is_finite() && centre.1.is_finite(), "a point");
    assert!(own.len() <= world.units().len(), "the player's units are units");
    Some(centre)
}

/// A test's camera: over the person's own units, or the map's centre without any.
#[cfg(test)]
pub fn camera_over(world: Option<&World<'_>>, player: u8, side: f32) -> view::scene::Camera {
    assert!(side > 0.0, "a map with tiles");
    let start = world.and_then(|w| centre_of(w, player));
    let (x, y) = start.unwrap_or((side / 2.0, side / 2.0));
    assert!((0.0..=side).contains(&x) && (0.0..=side).contains(&y), "a point on the map");
    view::scene::Camera::top_down((x, y, 0.0), 4.0)
}

#[cfg(test)]
mod tests {
    use super::{Sim, World, advance, computer_data, computers};

    /// At 20 ticks a second the timer wakes every 50 ms and each wake runs at most two ticks:
    /// a frame inside one interval runs none, a frame crossing into the next two, a long one
    /// no more than a frame's. A rate of 30 wakes every 33 ms.
    #[test]
    fn a_game_behind_catches_up_two_ticks_a_wake() {
        use std::time::Duration;
        let within = |rate, before, now| {
            super::ticks_within(rate, Duration::from_millis(before), Duration::from_millis(now))
        };
        assert_eq!(within(20, 1001, 1017), 0, "between two wakes");
        assert_eq!(within(20, 1040, 1056), 2, "across one");
        assert_eq!(within(20, 1000, 1050), 2, "a whole interval");
        assert_eq!(within(20, 1000, 1100), 4, "across two");
        assert_eq!(within(20, 0, 60_000), super::TICKS_PER_FRAME_MAX, "a frame's work bounded");
        assert_eq!(within(30, 0, 33), 2, "floor(1000 / 30)");
        assert_eq!(within(20, 1017, 1017), 0, "paused");
        // Played at 60 frames a second, a game on time never waits for the limit.
        let frame = |n: u64| n * 1_000 / 60;
        let mut run = 0;
        for n in 0..600 {
            let due = u32::try_from(frame(n + 1) / 50).unwrap();
            run += within(20, frame(n), frame(n + 1)).min(due - run);
            assert_eq!(run, due, "frame {n}");
        }
    }

    /// Waterloo's players carry their names (and some their civilizations) for the diplomacy
    /// form, by slot.
    #[test]
    fn players_have_names() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let labels = Sim::from_path(&root, path).unwrap().player_labels();
        eprintln!("{labels:?}");
        assert!(labels.len() > 1, "players are listed");
        assert!(labels.values().filter(|(name, _)| !name.is_empty()).count() > 1, "named");
    }

    /// The briefing's map picture is the one the scenario's text 6 names: Waterloo's
    /// "British_11" is the campaign's `een1ve1s_british_11.jpg` beside it; a skirmish or a
    /// stem of `<NONE>` has none.
    #[test]
    fn the_briefing_map_is_the_scenarios_picture() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let map = super::map_picture(path, "British_11\n").expect("the map picture");
        assert!(map.width >= 640 && map.height >= 480, "{}x{}", map.width, map.height);
        assert!(super::map_picture(path, "<NONE>").is_none(), "no map named");
        assert!(super::map_picture(path, "").is_none(), "nothing named");
        assert!(super::map_picture(path, "British_99").is_none(), "no such picture");
    }

    /// The briefing's media as the Movie button finds them: Waterloo names no movie and the
    /// sound "British11_Introduction", the campaign's `een1ve1s_british11_introduction.mp3`;
    /// a sound no folder has, or "<NONE>", is none.
    #[test]
    fn the_briefing_sound_is_the_scenarios() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let found = super::briefing_media(&root, path, ("<NONE>", "British11_Introduction\n"));
        assert_eq!(found, (None, Some("British11_Introduction.mp3".to_owned())));
        assert_eq!(super::briefing_media(&root, path, ("", "British99_Nothing")), (None, None));
        assert_eq!(super::briefing_media(&root, path, ("<none>", "<NONE>")), (None, None));
    }

    /// A map picture with no ".jpg" is read from its ".tga", as `OpenScenarioFile_005d6978`
    /// tries the second extension: a 2 by 1 TGA (blue then red, stored bottom row first, BGR)
    /// beside a scenario, under the archive's prefix, reads with its texels from the top left.
    #[test]
    fn a_tga_map_picture_is_read() {
        let folder = std::env::temp_dir().join(format!("ee-tga-map-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut tga = vec![0u8, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 1, 0, 24, 0];
        tga.extend_from_slice(&[255, 0, 0, 0, 0, 255]);
        std::fs::write(folder.join("een1_isles_1.TGA"), &tga).unwrap();
        let scenario = folder.join("een1_isles.scn");
        let map = super::map_picture(scenario.to_str().unwrap(), "Isles_1");
        std::fs::remove_dir_all(&folder).unwrap();
        let map = map.expect("the .tga read");
        assert_eq!((map.width, map.height), (2, 1));
        assert_eq!(map.pixels, [0xff00_00ff, 0xffff_0000], "blue, then red");
    }

    /// Seen in play (2026-11-26): Waterloo's citizens looked prehistoric, because the epochs'
    /// graphic, sound and button effects were skipped at the start. Waterloo's players start in
    /// the Napoleonic epoch (8), and the epochs' tech effects replay as the start does
    /// (`game::media`): every player's citizens (class 32) take the Medieval graphic (282, set by
    /// epoch 5, the last below 8 to set one) and its citizen button (297), the female citizens
    /// (480) graphic 591, where both drew their Prehistoric graphics (54, 718) before. Each one's
    /// frame lies inside the new graphic's animation.
    #[test]
    fn waterloos_citizens_take_the_epochs_look() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = Sim::from_path(&root, path).unwrap();
        let world = simulation.world().unwrap();
        let own = |class: u16| world.class(class).unwrap().graphic;
        assert_eq!((own(32), own(480)), (54, 718), "the citizens' own graphics");
        let citizens: Vec<&game::units::Unit> =
            world.units().iter().filter(|u| u.alive && matches!(u.class, 32 | 480)).collect();
        let places: Vec<_> = citizens.iter().map(|u| (u.owner, u.class, u.x, u.y)).collect();
        eprintln!("{} citizens (owner, class, x, y): {places:?}", citizens.len());
        assert!(!citizens.is_empty(), "Waterloo has citizens");
        for citizen in &citizens {
            let stats = world.kind(citizen.owner, citizen.class);
            let wanted = if citizen.class == 32 { (282, 297) } else { (591, 885) };
            assert_eq!((stats.graphic, stats.button), wanted, "player {}", citizen.owner);
            let playing = stats.animations[usize::from(citizen.animation)];
            let frames = playing.start.min(playing.end)..=playing.end.max(playing.start);
            assert!(frames.contains(&citizen.frame), "a frame of the new graphic");
        }
    }

    /// In Waterloo's running world, with the unit sets and area templates loaded, heroes and
    /// buildings lend morale: after the first 2000 ms beat some unit holds morale.
    #[test]
    fn heroes_lend_morale_in_a_campaign() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = Sim::from_path(&root, path).unwrap();
        let mut world = simulation.world().unwrap();
        // The first beat is the 40th tick (`game::areas::beat_due`).
        for _ in 0..40 {
            world.step();
        }
        let lifted = world.units().iter().filter(|u| u.alive && u.morale > 0).count();
        eprintln!("{lifted} units hold morale");
        assert!(lifted > 0, "area effects reach units in the live game");
    }

    /// Seen in play (2026-11-26): a mounted unit did not face the way it rode, went on walking on
    /// the spot after it arrived, and attacked trees. In Waterloo the Duke of Wellington, told to
    /// walk toward the forest, runs his unit AI script (the app gave the world none, so every
    /// unit took the unscripted walk, which never turns), faces the way he moves on every tick he
    /// steps along his facing, and on arriving goes Idle with an idle animation; idle by the
    /// trees, he never takes one of the world's trees or rocks for a target, though the scenario
    /// puts his player at war with slot 0.
    #[test]
    fn wellington_faces_his_way_and_rests_by_the_trees() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = Sim::from_path(&root, path).unwrap();
        let wellington = (0..simulation.tables.classes.len())
            .find(|c| {
                let objects = super::database(&root, "dbobjects.dat").unwrap();
                let table =
                    db::Table::parse(&objects, db::generated::dbobjects::RECORD_BYTES).unwrap();
                let at = u32::try_from(*c).unwrap();
                at < table.count()
                    && db::generated::dbobjects::Row::new(table.record(at).unwrap())
                        .unwrap()
                        .name()
                        .starts_with(b"x09 Wellington")
            })
            .unwrap();
        let mut world = simulation.world().unwrap();
        let duke =
            *world.units().iter().find(|u| u.alive && usize::from(u.class) == wellington).unwrap();
        assert_ne!(duke.action, 0, "a scripted unit");
        assert!(world.at_war(duke.owner, 0), "Waterloo's diplomacy: at war with the world");
        let goal =
            (u16::try_from(duke.tile().0 - 6).unwrap(), u16::try_from(duke.tile().1 + 4).unwrap());
        let action = game::command::Action::Move { unit: duke.id, goal };
        let order =
            game::command::Command { tick: world.tick(), player: duke.owner, sequence: 0, action };
        world.submit(order).unwrap();
        let (mut last, mut stepped, mut facing) = (duke, 0u32, 0u32);
        for _ in 0..600 {
            world.step();
            let now = *world.unit(duke.id).unwrap();
            if now.speed > 0.0 && (now.x, now.y) != (last.x, last.y) {
                let along = (-now.yaw.sin(), now.yaw.cos());
                let (dx, dy) = (now.x - last.x, now.y - last.y);
                let length = (dx * dx + dy * dy).sqrt();
                stepped += 1;
                facing += u32::from((along.0 * dx + along.1 * dy) / length > 0.99);
            }
            if let game::behavior::Target::Unit { id, .. } = now.goal.target {
                assert_ne!(world.unit(id).unwrap().owner, 0, "the world's trees are no target");
            }
            last = now;
        }
        eprintln!("{facing} of {stepped} steps along his facing");
        assert!(stepped > 20, "he walked");
        assert!(facing * 10 >= stepped * 9, "he faces his way");
        let rested = world.unit(duke.id).unwrap();
        assert_eq!(rested.speed, 0.0, "arrived");
        assert_eq!(rested.action, game::behavior::action::IDLE, "idle on arrival");
        let idle = [game::animation::IDLE, game::animation::IDLE_ALTERNATE];
        assert!(idle.contains(&rested.animation), "an idle animation: {}", rested.animation);
    }

    /// The combat handicap's level of a file's game (`CreateGame_0052599b`): the header's
    /// difficulty for a scenario, whatever the menus keep, which its triggers compare; the
    /// menus' for a campaign (00525f92); and a saved game's own again.
    #[test]
    fn a_files_handicap_is_its_headers_but_a_campaigns() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let path =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        let Ok(bytes) = std::fs::read(&path) else {
            eprintln!("no game data; skipping");
            return;
        };
        let parsed = scenario::Scenario::parse(&bytes).unwrap();
        let written = u8::try_from(parsed.header.options[9]).unwrap();
        assert!(written < 3, "a difficulty in range");
        let level = |chosen: Option<(u8, bool)>, saved: bool| {
            let mut sim = Sim::from_path(&root, path.to_str().unwrap()).unwrap();
            if let Some((chosen, campaign)) = chosen {
                sim.set_difficulty(chosen, campaign);
                let level = match sim.difficulty() {
                    game::computer::Difficulty::Easy => 0,
                    game::computer::Difficulty::Medium => 1,
                    game::computer::Difficulty::Hard | game::computer::Difficulty::Other => 2,
                };
                assert_eq!(level, chosen);
            }
            if saved {
                sim.resume_saved_game(&bytes).unwrap();
            }
            sim.world().unwrap().handicap_level()
        };
        assert_eq!(level(None, false), written);
        for chosen in 0..3 {
            assert_eq!(level(Some((chosen, false)), false), written, "a scenario's file");
            assert_eq!(level(Some((chosen, true)), false), chosen, "a campaign's choice");
        }
        assert_eq!(level(Some((0, true)), true), written, "a saved game's");
    }

    /// Every player of every campaign's scenario starts with an interface graphic that names a
    /// pair of textures, as a skirmish's do (`crate::skirmish`): the in-game form is never drawn
    /// without one.
    #[test]
    fn a_scenario_starts_with_its_interface_graphics() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(campaigns) = std::fs::read_dir(root.join("game/campaigns")) else {
            eprintln!("no game data; skipping");
            return;
        };
        let skins = crate::skin::Skins::load(&root);
        let mut lacking = Vec::new();
        let mut players = 0;
        for campaign in campaigns {
            let folder = campaign.unwrap().path().join("scenarios");
            let Ok(files) = std::fs::read_dir(folder) else { continue };
            for file in files {
                let path = file.unwrap().path();
                if path.extension().is_none_or(|e| !e.eq_ignore_ascii_case("scn")) {
                    continue;
                }
                let mut sim = Sim::from_path(&root, path.to_str().unwrap()).unwrap();
                let world = sim.world().unwrap();
                for player in 1..17u8 {
                    let Some(state) = world.player(player) else { continue };
                    players += 1;
                    if !skins.graphics.contains_key(&state.interface_graphic) {
                        let name = path.file_name().unwrap().to_string_lossy().into_owned();
                        lacking.push((name, player, state.epoch, state.interface_graphic));
                    }
                }
            }
        }
        assert!(players > 0, "scenarios with players");
        assert_eq!(lacking, [], "of {players} players");
    }

    /// A civilization is found by its file's name, whatever the case, and gives its powers; an
    /// unknown name gives none.
    #[test]
    fn civilizations_are_found_by_name() {
        let mut file = Vec::new();
        file.extend_from_slice(&6u32.to_le_bytes());
        file.extend_from_slice(b"France");
        file.extend_from_slice(&1u32.to_le_bytes());
        file.extend_from_slice(&(3u32 << 6 | 1).to_le_bytes());
        let files = std::collections::BTreeMap::from([("france".to_string(), file)]);
        let powers = world_builder::tables::powers_of("France", &files).unwrap();
        assert_eq!(powers, [game::civilization::Power { category: 3, slot: 1 }]);
        assert!(world_builder::tables::powers_of("FRANCE", &files).is_some(), "whatever the case");
        assert!(world_builder::tables::powers_of("French", &files).is_none(), "no such file");
    }

    /// Waterloo's player records keep their civilizations' powers: some player gets powers.
    #[test]
    fn scenarios_keep_their_civilizations() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let simulation = Sim::from_path(&root, path).unwrap();
        let powers = simulation.civilization_powers();
        eprintln!(
            "{} players with powers: {:?}",
            powers.len(),
            powers.iter().map(|(s, p)| (*s, p.len())).collect::<Vec<_>>()
        );
        assert!(!powers.is_empty(), "civilizations come with their powers");
    }

    /// A scenario's header gives its victory settings: whether victory is allowed and how many
    /// wonders win, within the game's limit of six.
    #[test]
    fn a_saved_game_resumes_where_it_was_saved() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let file = std::fs::read(path).unwrap();
        // The scenario as a saved game ninety seconds in: its multiplayer chunk's clock set.
        let parsed = scenario::Scenario::parse(&file).unwrap();
        let chunk = parsed.chunks().flatten().find(|c| c.kind == scenario::ChunkKind::Other(8));
        let chunk = chunk.unwrap();
        let mut physics = vec![0u8; chunk.unpacked_bytes() as usize];
        chunk.read_into(&mut physics).unwrap();
        let version = (chunk.major, chunk.minor);
        scenario::physics::set_game_milliseconds(&mut physics, version, 90_000.0).unwrap();
        let mut saved = vec![0u8; file.len() + physics.len()];
        let bodies = [(scenario::ChunkKind::Other(8), &physics[..])];
        let length = scenario::replace_chunks(&file, &bodies, &mut saved).unwrap();
        saved.truncate(length as usize);
        let mut simulation = Sim::load(&root, &saved).unwrap();
        simulation.resume_saved_game(&saved).unwrap();
        let mut ids = Vec::new();
        scenario::players::read(&simulation.file.players_chunk.clone(), &mut |_| {}, &mut |u| {
            ids.push(u.unit_id);
        })
        .unwrap();
        let world = simulation.world().unwrap();
        // Ninety seconds in the file's own steps: Waterloo's world chunk runs at 1.5, 75 ms.
        assert_eq!(world.time_step().milliseconds_rounded, 75, "the file's speed");
        assert_eq!(world.tick(), 1200, "ninety seconds of 75 ms ticks");
        assert_eq!(world.now_milliseconds(), 90_000, "the original's clock as written");
        assert!(world.units().len() > 100, "the battle's armies");
        assert!(world.units().iter().all(|u| ids.contains(&u.id)), "every unit with its own id");
    }

    #[test]
    fn scenarios_set_their_victory() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let simulation = Sim::from_path(&root, path).unwrap();
        eprintln!(
            "victory allowed {}, wonders needed {}",
            simulation.file.victory.0, simulation.file.victory.1
        );
        assert!(simulation.file.victory.1 <= 6, "within the game's limit");
    }

    /// A generated game gives every seat `dbworld` row 0x4c's points, as `CreateGame`
    /// (0052599b) sets them, and the custom civilizations option makes points limit a purchase
    /// in play (`DAT_00918c22`): a code past the points is then refused, where without the
    /// option it is bought.
    #[test]
    fn custom_civilizations_limit_a_purchase_by_the_starting_points() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join(crate::skirmish::SCRIPTS).exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let choices = crate::skirmish::choices(&root).unwrap();
        let setup = crate::setup::Setup::new(choices.clone(), 2026);
        for custom in [false, true] {
            let skirmish = crate::skirmish::build(&root, &setup.settings, &choices).unwrap();
            let points = skirmish.terms.civilization_points;
            assert!(points > 0, "the user's data gives points to spend");
            let mut sim = Sim::generated(&root, skirmish).unwrap();
            sim.set_custom_civilizations(custom);
            let world = sim.world().unwrap();
            assert_eq!(world.civilizations().points_limited(), custom, "the option");
            for player in 1..world.player_count() {
                assert_eq!(world.civilization_points(player), points, "row 0x4c's points");
            }
        }
    }

    /// What the ticks send as the person's input depends on the ticks alone, not on how many a
    /// frame runs: a computer player against a person whose citizens lay granaries at tick 10,
    /// each of which sends a replant when laid and again when finished (`game::local_input`).
    /// Played to tick 2400 at one, two and four ticks a frame, the recordings (every tick's
    /// commands and checksum) are the same bytes, and they hold replants.
    #[test]
    fn the_orders_the_ticks_send_do_not_depend_on_the_frames() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join(crate::skirmish::SCRIPTS).exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let choices = crate::skirmish::choices(&root).unwrap();
        let mut built = crate::setup::Setup::new(choices.clone(), 11);
        built.settings.map_size = 0;
        built.set_epoch_start(5);
        let types = crate::skirmish::map_types(&root);
        let plains = types.iter().position(|t| t == "Plains").unwrap();
        built.settings.map_type = u16::try_from(plains).unwrap();
        let skirmish = crate::skirmish::build(&root, &built.settings, &choices).unwrap();
        let mut simulation = Sim::generated(&root, skirmish).unwrap();
        let mut world = simulation.world().unwrap();
        world.set_stockpile(1, [0, 0, 5000, 5000, 5000, 5000, 5000]);
        let start = crate::snapshot(&world, None);
        let data = computer_data(&root).unwrap();
        let mut played: Vec<(Vec<u8>, u64)> = Vec::new();
        for ticks_a_frame in [1, 2, 4] {
            game::save::load_game(&mut world, None, &start).unwrap();
            let name = format!("ee-app-frames-{}-{ticks_a_frame}.replay", std::process::id());
            let file = std::env::temp_dir().join(name).to_str().unwrap().to_owned();
            let recorder = crate::tape::Recorder::new(
                file.clone(),
                &start,
                world.player_count(),
                ("frames", &[]),
            );
            let mut tape = crate::tape::Tape::Record(recorder);
            let difficulty = game::computer::Difficulty::Medium;
            let mut players = computers((&world, &data), 1, difficulty);
            let mut selection = crate::select::Selection::new(1);
            let mut run = |world: &mut World<'_>, selection: &mut crate::select::Selection, to| {
                for _ in 0..to {
                    let due = (world.tick() + ticks_a_frame).min(to);
                    if world.tick() == to {
                        break;
                    }
                    let due = std::time::Duration::from_millis(u64::from(due) * 50);
                    let before = world.tick();
                    advance(world, &mut players, due, &mut tape).unwrap();
                    assert!(world.tick() > before, "a frame always goes on");
                    selection.send_local_inputs(world);
                }
                assert_eq!(world.tick(), to, "played to the tick asked for");
            };
            run(&mut world, &mut selection, 10);
            lay_granaries(&mut world, &mut selection);
            run(&mut world, &mut selection, 2400);
            let end = world.checksum();
            drop(tape);
            played.push((std::fs::read(&file).unwrap(), end));
            std::fs::remove_file(&file).unwrap();
        }
        let replants = replants(&played[0].0);
        eprintln!("replants sent at ticks {replants:?}");
        assert!(replants.iter().any(|tick| (tick - 10) % 4 != 0), "inside a frame of four ticks");
        assert_eq!(played[0].1, played[1].1, "two ticks a frame");
        assert_eq!(played[0].1, played[2].1, "four ticks a frame");
        assert!(played[0].0 == played[1].0 && played[0].0 == played[2].0, "every order");
    }

    /// Sends each of player 1's citizens to lay a granary at the nearest place it fits.
    fn lay_granaries(world: &mut World<'_>, selection: &mut crate::select::Selection) {
        const GRANARY: u16 = 52;
        let own = world.units().iter().filter(|u| u.alive && u.owner == 1);
        let citizens: Vec<_> =
            own.filter(|u| matches!(u.class, 32 | 480)).map(|u| (u.id, u.tile())).collect();
        assert!(!citizens.is_empty(), "citizens to build");
        let placer = world.placer(Some(1), false);
        let mut orders: Vec<game::command::Action> = Vec::new();
        let mut laid: Vec<(i32, i32)> = Vec::new();
        for (unit, (x, y)) in citizens {
            let (x, y) = (i32::try_from(x).unwrap(), i32::try_from(y).unwrap());
            let mut near: Vec<(i32, i32)> =
                (-14..=14).flat_map(|dy| (-14..=14).map(move |dx| (x + dx, y + dy))).collect();
            near.sort_by_key(|t| (t.0 - x).pow(2) + (t.1 - y).pow(2));
            // Apart from the others, so that each has room for farms.
            let found = near.into_iter().find(|tile| {
                laid.iter().all(|l| (l.0 - tile.0).abs().max((l.1 - tile.1).abs()) >= 6)
                    && world.can_place(&placer, GRANARY, *tile, true)
            });
            let Some((x, y)) = found else { continue };
            laid.push((x, y));
            let tile = (u16::try_from(x).unwrap(), u16::try_from(y).unwrap());
            orders.push(game::command::Action::Build { unit, class: GRANARY, tile });
        }
        assert!(!orders.is_empty(), "a granary fits somewhere");
        for order in orders {
            selection.command(world, order);
        }
    }

    /// The ticks of a recording whose commands hold a replant, one for each.
    fn replants(recording: &[u8]) -> Vec<u32> {
        let parsed = lockstep::replay::Replay::parse(recording).unwrap();
        let mut ticks = Vec::new();
        for record in parsed.records() {
            let lockstep::replay::Record::Turn(message) = record.unwrap() else { continue };
            let (turn, commands) = lockstep::wire::decode_turn(message).unwrap();
            let replant = |c: &game::command::Command| {
                matches!(c.action, game::command::Action::Replant { .. })
            };
            ticks.extend(commands.filter(replant).map(|_| turn.first_tick));
        }
        ticks
    }
}
