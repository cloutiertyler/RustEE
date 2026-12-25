//! The lobby's remembered game options (`notes/options.md` 5): the registry's `Game Options`
//! subkey (`HKEY_CURRENT_USER\Software\SSSI\Empire Earth\Game Options`, `008a9d78`). The loader
//! (`LoadRegistryGameOptions_0052a19a`) reads each value into the game options object, taking a
//! default and writing it back for one that is absent; the saver (`FUN_0052b80c`) writes them
//! all out, and NeoEE's lobby, which calls them as the original does, opens with the last game's
//! options.
//!
//! The port has no registry: the subkey is the file [`PATH`], one `name=value` line a value
//! under the original's own names. Fifteen are numbers read as stored (a yes or no is true when
//! 1, `Record Game` `+0x409`, `Reveal Map` `+0x407`, `Allow Custom Civs` `+0x40a`, `Lock Teams`
//! `+0x405`, `Lock Speed` `+0x406`, `Cheat Codes` `+0x408`); `Map Type` (`+0x3ac`) is the map
//! type's name, `Continental` by default. The setup screen takes the ones it has (`apply`); the
//! rest are kept as they were read, so a file written here is one the original reads back.

use lockstep::original_room as room;

use crate::setup::{DIFFICULTIES, EPOCHS, RANDOM_EPOCH, SIZES, SPEEDS, Setup, WONDERS_MAX};

/// Where the port keeps the subkey, beside its options file.
pub const PATH: &str = "game/game_options.txt";

/// The map type the loader writes for an absent `Map Type` (`008a9e98`).
pub const DEFAULT_MAP_TYPE: &str = "Continental";

/// The numeric values in the loader's order, with the defaults it writes back
/// (`FUN_0052a19a`: the constructor's own at each offset).
pub const NUMBERS: [(&str, u32); 15] = [
    ("Map Size", 1),
    ("Starting Resources", 5),
    ("Starting Epoch", 0),
    ("Ending Epoch", 13),
    ("Game Unit Limit", 500),
    ("Wonders For Victory", 3),
    ("Game Variant", 2),
    ("Difficulty Level", 1),
    ("Game Speed", 1),
    ("Record Game", 0),
    ("Reveal Map", 0),
    ("Allow Custom Civs", 1),
    ("Lock Teams", 0),
    ("Lock Speed", 0),
    ("Cheat Codes", 1),
];

/// The places of the values the setup screen holds, in [`NUMBERS`].
const SIZE: usize = 0;
const RESOURCES: usize = 1;
const EPOCH_START: usize = 2;
const EPOCH_END: usize = 3;
const UNIT_LIMIT: usize = 4;
const WONDERS: usize = 5;
const VARIANT: usize = 6;
const DIFFICULTY: usize = 7;
const SPEED: usize = 8;
/// `Record Game`, then the boxes' values in `lobby_messages::Check`'s order: `Reveal Map`,
/// `Allow Custom Civs` (the lobby's Team Islands box, option 0xc, `+0x406`), `Lock Teams`,
/// `Lock Speed` and `Cheat Codes`.
const RECORD: usize = 9;
const CHECKS: usize = 10;

/// What the subkey holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remembered {
    pub map_type: String,
    pub numbers: [u32; NUMBERS.len()],
}

impl Default for Remembered {
    /// The loader's defaults, every value absent.
    fn default() -> Remembered {
        let made = Remembered {
            map_type: DEFAULT_MAP_TYPE.to_owned(),
            numbers: NUMBERS.map(|(_, default)| default),
        };
        assert_eq!(made.numbers[SIZE], 1, "a medium map");
        assert_eq!(made.numbers[EPOCH_END], 13, "to the last epoch");
        made
    }
}

impl Remembered {
    /// Reads `name=value` lines; a value absent, or not a number where one is read, is the
    /// default, as the loader takes it. Names the port does not know are ignored.
    pub fn parse(text: &str) -> Remembered {
        let mut made = Remembered::default();
        for line in text.lines().take(64) {
            let Some((name, value)) = line.split_once('=') else { continue };
            let (name, value) = (name.trim(), value.trim());
            if name == "Map Type" {
                if !value.is_empty() && value.len() < 256 {
                    made.map_type = value.to_owned();
                }
            } else if let Some(at) = NUMBERS.iter().position(|(n, _)| *n == name)
                && let Ok(number) = value.parse::<u32>()
            {
                made.numbers[at] = number;
            }
        }
        assert!(!made.map_type.is_empty(), "a map type");
        assert!(made.numbers.len() == NUMBERS.len(), "a value each");
        made
    }

    /// The subkey as lines, every value, in the saver's order.
    pub fn encode(&self) -> String {
        let mut text = format!("Map Type={}\n", self.map_type);
        for ((name, _), value) in NUMBERS.iter().zip(self.numbers) {
            text.push_str(&format!("{name}={value}\n"));
        }
        assert_eq!(text.lines().count(), NUMBERS.len() + 1, "a line a value");
        assert!(Remembered::parse(&text) == *self, "read back as written");
        text
    }

    /// The subkey at `path`; the defaults when the file is missing.
    pub fn load(path: &std::path::Path) -> Remembered {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        assert!(path.as_os_str().len() < 4096, "a path");
        Remembered::parse(&text)
    }

    /// Writes the subkey to `path`; false when it cannot be written.
    pub fn save(&self, path: &std::path::Path) -> bool {
        let written = std::fs::write(path, self.encode()).is_ok();
        assert!(path.as_os_str().len() < 4096, "a path");
        written
    }

    /// Sets the difficulty in the subkey at `path` to `level`, when it is another; false when it
    /// cannot be written.
    pub fn keep_difficulty(path: &std::path::Path, level: u32) -> bool {
        assert!(level < u32::from(DIFFICULTIES), "easy, medium or hard");
        let mut kept = Remembered::load(path);
        if kept.numbers[DIFFICULTY] == level {
            return true;
        }
        kept.numbers[DIFFICULTY] = level;
        assert_eq!(kept.numbers.len(), NUMBERS.len(), "a value each");
        kept.save(path)
    }

    /// Puts the values the setup screen holds in `setup`, each held within what the user's data
    /// offers (`FUN_00524b8f`'s ranges): the map type by its name among `map_types`, a value
    /// outside its range left as the setup has it.
    pub fn apply(&self, setup: &mut Setup, map_types: &[String]) {
        let choices = setup.choices.clone();
        let settings = &mut setup.settings;
        if let Some(at) = map_types.iter().position(|n| n.eq_ignore_ascii_case(&self.map_type))
            && let Ok(at) = u16::try_from(at)
            && at < choices.map_types
        {
            settings.map_type = at;
        }
        let n = &self.numbers;
        let small = |value: u32, limit: u8| u8::try_from(value).ok().filter(|v| *v < limit);
        settings.map_size = small(n[SIZE], SIZES).unwrap_or(settings.map_size);
        settings.resources = small(n[RESOURCES], choices.resources).unwrap_or(settings.resources);
        let end = small(n[EPOCH_END], EPOCHS).unwrap_or(settings.epoch_end);
        let start = small(n[EPOCH_START], RANDOM_EPOCH + 1).unwrap_or(settings.epoch_start);
        if start == RANDOM_EPOCH || start <= end {
            (settings.epoch_start, settings.epoch_end) = (start, end);
        }
        let (low, high) = choices.population;
        if (low..=high).contains(&n[UNIT_LIMIT]) {
            settings.population_limit = n[UNIT_LIMIT];
        }
        settings.wonders = small(n[WONDERS], WONDERS_MAX + 1).unwrap_or(settings.wonders);
        if let Some(variant) = small(n[VARIANT], u8::MAX).filter(|v| choices.variants.contains(v)) {
            settings.variant = variant;
        }
        settings.difficulty = small(n[DIFFICULTY], DIFFICULTIES).unwrap_or(settings.difficulty);
        settings.speed = small(n[SPEED], SPEEDS).unwrap_or(settings.speed);
        // A yes or no is true when 1 (the module's note).
        settings.extras.record_games = n[RECORD] == 1;
        for (check, value) in settings.extras.checks.iter_mut().zip(&n[CHECKS..]) {
            *check = *value == 1;
        }
        assert!(settings.epoch_start == RANDOM_EPOCH || settings.epoch_start <= settings.epoch_end);
        assert!(setup.check().is_ok(), "the remembered options still start");
    }

    /// The options a LAN room opens with, in the order the original sets them (`FUN_0067f1d4`
    /// hands the remembered options to `FUN_0067eea4`): the map type by its place among
    /// `generators` (the first for one that is not there), the variant counted from 0, the rest
    /// as they are; the room drops a value past its option's range. Victory is on: the loader
    /// reads `Victory Allowed` and then sets `+0x400` to 1 whatever it held (the end of
    /// `FUN_0052a19a`), so a new room is always a game somebody can win.
    pub fn room_options(&self, generators: &[String]) -> [(u8, u32); 15] {
        let n = &self.numbers;
        let place = generators.iter().position(|g| g.eq_ignore_ascii_case(&self.map_type));
        let map_type = place.and_then(|at| u32::try_from(at).ok()).unwrap_or(0);
        let flag = |at: usize| u32::from(n[CHECKS + at] == 1);
        let options = [
            (room::MAP_TYPE, map_type),
            (room::MAP_SIZE, n[SIZE]),
            (room::RESOURCES, n[RESOURCES]),
            (room::STARTING_EPOCH, n[EPOCH_START]),
            (room::ENDING_EPOCH, n[EPOCH_END]),
            (room::VARIANT, n[VARIANT].wrapping_sub(1)),
            (room::DIFFICULTY, n[DIFFICULTY]),
            (room::SPEED, n[SPEED]),
            (room::UNIT_LIMIT, n[UNIT_LIMIT]),
            (room::WONDERS, n[WONDERS]),
            (room::REVEAL_MAP, flag(0)),
            (room::CUSTOM_CIVILIZATIONS, flag(1)),
            (room::LOCK_TEAMS, flag(2)),
            (room::LOCK_SPEED, flag(3)),
            (room::VICTORY, 1),
        ];
        assert!(options.iter().all(|(option, _)| *option != room::GAME_TYPE), "a random map");
        assert_eq!(options[14], (room::VICTORY, 1), "a game somebody can win");
        options
    }

    /// What the next room opens with after a random map started from `options` by their number:
    /// the inverse of [`Remembered::room_options`], over what this has that a room does not.
    pub fn after_room(&self, options: &dyn Fn(u8) -> u32, generators: &[String]) -> Remembered {
        let mut made = self.clone();
        let map_type = usize::try_from(options(room::MAP_TYPE)).ok();
        if let Some(name) = map_type.and_then(|at| generators.get(at)) {
            made.map_type.clone_from(name);
        }
        for (at, option) in [
            (SIZE, room::MAP_SIZE),
            (RESOURCES, room::RESOURCES),
            (EPOCH_START, room::STARTING_EPOCH),
            (EPOCH_END, room::ENDING_EPOCH),
            (UNIT_LIMIT, room::UNIT_LIMIT),
            (WONDERS, room::WONDERS),
            (DIFFICULTY, room::DIFFICULTY),
            (SPEED, room::SPEED),
            (CHECKS, room::REVEAL_MAP),
            (CHECKS + 1, room::CUSTOM_CIVILIZATIONS),
            (CHECKS + 2, room::LOCK_TEAMS),
            (CHECKS + 3, room::LOCK_SPEED),
        ] {
            made.numbers[at] = options(option);
        }
        made.numbers[VARIANT] = options(room::VARIANT) + 1;
        assert_eq!(made.numbers[RECORD], self.numbers[RECORD], "a room does not say");
        assert!(!made.map_type.is_empty(), "a map type");
        made
    }

    /// The values `setup` holds, over the ones this has that the setup screen does not (record
    /// game, reveal map and the rest, kept as read); `map_types` names the map type.
    pub fn with(&self, setup: &Setup, map_types: &[String]) -> Remembered {
        let s = &setup.settings;
        let mut made = self.clone();
        if let Some(name) = map_types.get(usize::from(s.map_type)) {
            made.map_type.clone_from(name);
        }
        made.numbers[SIZE] = u32::from(s.map_size);
        made.numbers[RESOURCES] = u32::from(s.resources);
        made.numbers[EPOCH_START] = u32::from(s.epoch_start);
        made.numbers[EPOCH_END] = u32::from(s.epoch_end);
        made.numbers[UNIT_LIMIT] = s.population_limit;
        made.numbers[WONDERS] = u32::from(s.wonders);
        made.numbers[VARIANT] = u32::from(s.variant);
        made.numbers[DIFFICULTY] = u32::from(s.difficulty);
        made.numbers[SPEED] = u32::from(s.speed);
        made.numbers[RECORD] = u32::from(s.extras.record_games);
        for (value, check) in made.numbers[CHECKS..].iter_mut().zip(s.extras.checks) {
            *value = u32::from(check);
        }
        assert_eq!(made.numbers.len(), self.numbers.len());
        assert!(!made.map_type.is_empty(), "a map type");
        made
    }
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_MAP_TYPE, NUMBERS, Remembered};
    use crate::setup::{Choices, Setup};

    fn choices() -> Choices {
        Choices {
            map_types: 4,
            resources: 6,
            variants: vec![0, 2, 3],
            population: (50, 1000),
            population_default: 500,
            citizens: 5,
        }
    }

    /// A room opens with the last game's options, in the room's own counting, and with victory
    /// on; a map type that is not among the generators is the first.
    #[test]
    fn a_room_opens_with_the_remembered_options() {
        use lockstep::original_room as room;
        let generators = ["Archipelago", "Continental"].map(str::to_owned);
        let opened = Remembered::default().room_options(&generators);
        let value = |option: u8| opened.iter().find(|(o, _)| *o == option).map(|(_, v)| *v);
        assert_eq!(value(room::MAP_TYPE), Some(1), "Continental, by name");
        assert_eq!(value(room::ENDING_EPOCH), Some(13));
        assert_eq!(value(room::UNIT_LIMIT), Some(500));
        assert_eq!(value(room::VARIANT), Some(1), "the second, counted from 0");
        assert_eq!(value(room::VICTORY), Some(1), "somebody can win");
        assert_eq!(value(room::GAME_TYPE), None, "left a random map");
        let odd = Remembered::parse("Map Type=Nowhere\nGame Variant=0\nLock Speed=1");
        let opened = odd.room_options(&generators);
        assert_eq!(opened[0], (room::MAP_TYPE, 0), "the first generator");
        assert!(opened.contains(&(room::LOCK_SPEED, 1)));
        // What the host started is what the next room opens with, victory on again.
        let chosen = [0, 3, 1, 2, 6, 9, 1, 2, 3, 1600, 5, 1, 0, 1, 1, 0];
        let after = odd.after_room(&|option| chosen[usize::from(option)], &generators);
        let after = Remembered::parse(&after.encode());
        for (option, value) in after.room_options(&generators) {
            let wanted = if option == room::VICTORY { 1 } else { chosen[usize::from(option)] };
            assert_eq!(value, wanted, "option {option}");
        }
    }

    /// An absent file is the loader's defaults (Continental, a medium map, resources 5, the
    /// epochs 0 to 13, 500 units, 3 wonders, variant 2, difficulty 1, speed 1, custom civs and
    /// cheat codes on); a file the port wrote reads back whole, and a line that is not a number
    /// keeps its default.
    #[test]
    fn the_subkey_reads_as_the_loader_does() {
        let none = Remembered::parse("");
        assert_eq!(none, Remembered::default());
        assert_eq!(none.map_type, DEFAULT_MAP_TYPE);
        assert_eq!(none.numbers, [1, 5, 0, 13, 500, 3, 2, 1, 1, 0, 0, 1, 0, 0, 1]);
        assert_eq!(NUMBERS.len(), 15);
        let mut changed = none.clone();
        changed.map_type = "Islands".to_owned();
        changed.numbers[4] = 300;
        assert_eq!(Remembered::parse(&changed.encode()), changed);
        let garbled = Remembered::parse("Game Unit Limit=lots\nWonders For Victory=2\nNo Such=7");
        assert_eq!((garbled.numbers[4], garbled.numbers[5]), (500, 2));
    }

    /// The lobby opens with what the last game held: a saved setup, written to a file and read
    /// back into a fresh one, has the same options; a map type or value the data does not offer
    /// leaves the fresh setup's own; values the screen lacks (reveal map) survive the trip.
    #[test]
    fn the_lobby_opens_with_the_last_games_options() {
        let names: Vec<String> =
            ["Continental", "Islands", "Inland", "Rivers"].into_iter().map(str::to_owned).collect();
        let mut setup = Setup::new(choices(), 5);
        setup.settings.map_type = 1;
        setup.settings.map_size = 3;
        setup.settings.epoch_start = 2;
        setup.settings.epoch_end = 9;
        setup.settings.population_limit = 250;
        setup.settings.wonders = 5;
        setup.settings.difficulty = 2;
        setup.settings.speed = 3;
        let mut kept = Remembered::default();
        kept.numbers[10] = 1; // Reveal Map, which the setup holds too.
        setup.settings.extras.checks[crate::lobby_messages::Check::LockSpeed.index()] = true;
        setup.settings.extras.record_games = true;
        let saved = kept.with(&setup, &names);
        let dir = std::env::temp_dir().join(format!("ee-game-options-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("game_options.txt");
        assert!(saved.save(&path));
        let loaded = Remembered::load(&path);
        assert_eq!(loaded, saved);
        let mut fresh = Setup::new(choices(), 5);
        assert_ne!(fresh.settings.map_size, 3, "the fresh setup differs");
        loaded.apply(&mut fresh, &names);
        let (a, b) = (&fresh.settings, &setup.settings);
        assert_eq!((a.map_type, a.map_size, a.epoch_start, a.epoch_end), (1, 3, 2, 9));
        assert_eq!((a.population_limit, a.wonders, a.difficulty, a.speed), (250, 5, 2, 3));
        assert_eq!(a.variant, b.variant);
        assert_eq!(loaded.numbers[10], 0, "reveal map is the setup's, off");
        assert_eq!((loaded.numbers[9], loaded.numbers[13]), (1, 1), "record game, lock speed");
        assert!(a.extras.record_games && a.extras.checks[3], "and they come back");
        assert!(a.extras.checks[1] && a.extras.checks[4], "custom civs and cheats keep defaults");
        let mut odd = Remembered::default();
        (odd.map_type, odd.numbers[0], odd.numbers[4]) = ("Nowhere".to_owned(), 99, 5);
        let mut other = Setup::new(choices(), 5);
        let before = other.settings.clone();
        odd.apply(&mut other, &names);
        assert_eq!(other.settings.map_type, before.map_type, "an unknown type stays");
        assert_eq!(other.settings.map_size, before.map_size, "a size out of range stays");
        assert_eq!(other.settings.population_limit, before.population_limit, "so does the limit");
        std::fs::remove_dir_all(&dir).ok();
    }
}
