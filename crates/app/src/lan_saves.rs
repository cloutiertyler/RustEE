//! A random-map game saved so that people can meet again and play on **[port]**.
//!
//! The port's own save (`game::save`) is the world's changing state alone: it loads only into a
//! world built from the same map and players, and a random map has no file to build one from
//! (`crate::saves`). So in front of it goes the [`Table`] the game was started from: the setup's
//! settings with the map's seed, the map script's name, and each lobby slot's person by name.
//! With it the LAN room can show the game (`won::lan`), serve the file to whoever lacks it, and
//! every machine builds the same map, loads the same state into it and seats the people by name
//! (`won::game::Build::Resumed`).
//!
//! The file: [`MAGIC`], the table's length (`u32`), the table as UTF-8 lines (the settings
//! encoded, the script, then a name a slot), then the save as it was before this
//! (`crate::saved_labels`, `game::save`). A save without the front still loads into the game it
//! was made in, as before.

use crate::setup::{FORM_SLOTS, SLOTS, Settings, world_player};
use lockstep::original_room::saved::{
    SAVED_CLOSED, SAVED_COMPUTER, SAVED_HUMAN, SAVED_OBSERVER, SavedGame, SavedPlayer,
};

/// The front's first four bytes.
pub const MAGIC: [u8; 4] = *b"EELT";
/// The longest table read: settings, a script's name and sixteen names.
const TABLE_BYTES_MAX: usize = 8192;
/// The longest name kept of a person.
const NAME_CHARACTERS_MAX: usize = 64;

/// What a game at a lobby's table was started from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub settings: Settings,
    /// The map script's name: its number among a machine's scripts may differ on another.
    pub script: String,
    /// Each slot's person; empty for a slot without one.
    pub names: [String; SLOTS],
}

/// A person in the room that resumes a game: the lobby block they sit in, and their name.
pub type Seated = (u8, String);

impl Table {
    /// The table of a game of `settings` on the map script `script`, whose slots' people are
    /// `names`.
    pub fn new(settings: Settings, script: &str, names: &[String; SLOTS]) -> Table {
        let mut kept: [String; SLOTS] = Default::default();
        for (at, slot) in settings.slots.iter().enumerate() {
            if slot.kind.person() {
                let whole = names[at].chars().filter(|c| !c.is_control());
                kept[at] = whole.take(NAME_CHARACTERS_MAX).collect();
            }
        }
        let table = Table { settings, script: script.to_owned(), names: kept };
        assert!(table.settings.slots.iter().any(|s| s.kind.person()), "someone played");
        assert!(!table.script.contains('\n'), "a file's name");
        table
    }

    /// `save` with this table in front of it.
    pub fn front(&self, save: &[u8]) -> Vec<u8> {
        assert!(!save.is_empty(), "something saved");
        let mut text = format!("{}\n{}", self.settings.encode(), self.script);
        for name in &self.names {
            text.push('\n');
            text.push_str(name);
        }
        let length = u32::try_from(text.len()).expect("a short table");
        assert!(text.len() <= TABLE_BYTES_MAX, "a table that reads back");
        [&MAGIC[..], &length.to_le_bytes(), text.as_bytes(), save].concat()
    }

    fn parse(text: &str) -> Result<Table, String> {
        let mut lines = text.split('\n');
        let settings = Settings::parse(lines.next().unwrap_or_default())?;
        let script = lines.next().ok_or("no map script")?.to_owned();
        let mut names: [String; SLOTS] = Default::default();
        for (at, name) in names.iter_mut().enumerate() {
            // A table written before the slots past the form's were kept has eight names.
            *name = match lines.next() {
                Some(name) => name.to_owned(),
                None if at >= FORM_SLOTS => String::new(),
                None => return Err("a slot without its line".to_owned()),
            };
        }
        if !settings.slots.iter().any(|s| s.kind.person()) {
            return Err("nobody played it".to_owned());
        }
        assert!(names.len() == SLOTS, "a name a slot");
        assert!(!script.contains('\n'), "one line");
        Ok(Table { settings, script, names })
    }

    /// The slots people played, in order.
    fn places(&self) -> Vec<usize> {
        let places: Vec<usize> =
            (0..SLOTS).filter(|at| self.settings.slots[*at].kind.person()).collect();
        assert!(!places.is_empty(), "someone played");
        assert!(places.windows(2).all(|w| w[0] < w[1]), "in order");
        places
    }

    /// The slot each of `people` plays on: the one whose person had their name, the first left
    /// when several did; then whoever is left, in the room's order, takes the slots nobody
    /// claimed, in order. Every machine draws the same from the same blocks. `Err` names the
    /// first person without a place.
    pub fn seats(&self, people: &[Seated]) -> Result<Vec<usize>, String> {
        let mut free = self.places();
        let mut seats: Vec<Option<usize>> = vec![None; people.len()];
        for (seat, (_, name)) in seats.iter_mut().zip(people) {
            if let Some(at) = free.iter().position(|slot| self.names[*slot] == *name) {
                *seat = Some(free.remove(at));
            }
        }
        for (seat, (_, name)) in seats.iter_mut().zip(people) {
            if seat.is_none() {
                if free.is_empty() {
                    return Err(name.clone());
                }
                *seat = Some(free.remove(0));
            }
        }
        let seats: Vec<usize> = seats.into_iter().flatten().collect();
        assert_eq!(seats.len(), people.len(), "a place each");
        assert!(seats.iter().all(|s| self.settings.slots[*s].kind.person()), "a person's");
        Ok(seats)
    }

    /// This table with `people` in their [`Table::seats`]: who plays now, under the names they
    /// have now, the missing still by theirs.
    pub fn seated(&self, people: &[Seated]) -> Result<Table, String> {
        let mut table = self.clone();
        for (slot, (_, name)) in self.seats(people)?.into_iter().zip(people) {
            table.names[slot].clone_from(name);
        }
        assert_eq!(table.settings, self.settings, "the same game");
        assert_eq!(table.places(), self.places(), "the same places");
        Ok(table)
    }

    /// The people of the save whose places `people` leave empty, by name.
    pub fn missing(&self, people: &[Seated]) -> Vec<&str> {
        let Ok(seats) = self.seats(people) else { return Vec::new() };
        let places = self.places();
        let empty: Vec<&str> = places
            .iter()
            .filter(|place| !seats.contains(place))
            .map(|place| self.names[*place].as_str())
            .collect();
        assert_eq!(empty.len() + people.len(), places.len(), "every place taken or missing");
        assert!(empty.len() < places.len() || people.is_empty(), "those here have places");
        empty
    }

    /// A name that several of the save's people had, if any did.
    pub fn repeated(&self) -> Option<&str> {
        let places = self.places();
        let name = |at: &usize| self.names[*at].as_str();
        let twice =
            (1..places.len()).find(|&at| places[..at].iter().any(|p| name(p) == name(&places[at])));
        assert!(places.len() > 1 || twice.is_none(), "one person has one name");
        twice.map(|at| name(&places[at]))
    }

    /// The world player of each of `people`, in their order.
    pub fn players(&self, people: &[Seated]) -> Result<Vec<u8>, String> {
        let seats = self.seats(people)?;
        let player = |slot: usize| {
            let slot = u8::try_from(slot).expect("sixteen slots");
            world_player(&self.settings, slot).expect("a person's slot has a player")
        };
        let players: Vec<u8> = seats.into_iter().map(player).collect();
        assert_eq!(players.len(), people.len(), "a player each");
        assert!(players.iter().all(|p| *p >= 1), "never nature");
        Ok(players)
    }

    /// Every person's name by the world player they play, for the chat, the diplomacy and the
    /// summary of the game.
    pub fn world_names(&self) -> Vec<(u8, String)> {
        let places = self.places();
        let named = |at: &usize| {
            let slot = u8::try_from(*at).expect("sixteen slots");
            world_player(&self.settings, slot).map(|player| (player, self.names[*at].clone()))
        };
        let names: Vec<(u8, String)> = places.iter().filter_map(named).collect();
        assert!(names.len() <= places.len(), "a name a person");
        assert!(names.iter().all(|(player, _)| *player >= 1), "never nature");
        names
    }

    /// The names as the room reads a saved game's (one byte a character).
    pub fn name_bytes(&self) -> [Vec<u8>; SLOTS] {
        let byte = |c: char| u8::try_from(u32::from(c)).unwrap_or(b'?');
        let bytes = core::array::from_fn(|at| self.names[at].chars().map(byte).collect());
        let bytes: [Vec<u8>; SLOTS] = bytes;
        assert_eq!(bytes.len(), self.names.len(), "a name a slot");
        assert!(bytes.iter().all(|b| b.len() <= NAME_CHARACTERS_MAX), "short");
        bytes
    }

    /// The game as the room takes one from a saved game's header, `names` being
    /// [`Table::name_bytes`]'s.
    pub fn room<'a>(&self, names: &'a [Vec<u8>; SLOTS]) -> SavedGame<'a> {
        use crate::lobby_messages::Check;
        use crate::setup::Kind;
        let (settings, extras) = (&self.settings, &self.settings.extras);
        let players = core::array::from_fn(|at| {
            let slot = settings.slots[at];
            SavedPlayer {
                kind: match slot.kind {
                    Kind::Computer => SAVED_COMPUTER,
                    Kind::Human => SAVED_HUMAN,
                    Kind::Observer => SAVED_OBSERVER,
                    Kind::Open | Kind::Closed => SAVED_CLOSED,
                },
                name: &names[at],
                colour: u32::from(slot.colour),
                team: u32::from(slot.team),
                citizens: u32::from(extras.citizens[at]),
            }
        });
        let check = |check: Check| extras.checks[check.index()];
        let game = SavedGame {
            players,
            map_size: u32::from(settings.map_size),
            resources: u32::from(settings.resources),
            starting_epoch: u32::from(settings.epoch_start),
            ending_epoch: u32::from(settings.epoch_end),
            variant: u32::from(settings.variant),
            difficulty: u32::from(settings.difficulty),
            speed: u32::from(settings.speed),
            unit_limit: settings.population_limit,
            wonders: u32::from(settings.wonders),
            reveal: check(Check::RevealMap),
            custom_civilizations: check(Check::TeamIslands),
            lock_teams: check(Check::LockTeams),
            lock_speed: check(Check::LockSpeed),
            victory: settings.victory,
        };
        assert!(game.players.iter().any(|p| p.kind != SAVED_COMPUTER), "people");
        assert!(game.speed <= 3, "one of four speeds");
        game
    }
}

/// The table in front of a save, and the save behind it; no table and the file whole when it
/// has none. `Err` for a front that is cut short or does not read.
pub fn split(file: &[u8]) -> Result<(Option<Table>, &[u8]), String> {
    let Some(rest) = file.strip_prefix(&MAGIC) else { return Ok((None, file)) };
    let cut = || "the saved game's table is cut short".to_owned();
    let (length, rest) = rest.split_first_chunk::<4>().ok_or_else(cut)?;
    let length = usize::try_from(u32::from_le_bytes(*length)).map_err(|e| e.to_string())?;
    if length > TABLE_BYTES_MAX {
        return Err("the saved game's table is too long".to_owned());
    }
    let (text, save) = rest.split_at_checked(length).ok_or_else(cut)?;
    let text = std::str::from_utf8(text).map_err(|e| e.to_string())?;
    let table = Table::parse(text)?;
    assert!(save.len() < file.len(), "the front was taken off");
    assert!(table.names.len() == SLOTS, "a name a slot");
    Ok((Some(table), save))
}

/// The table of the saved game in `file`, when a room can resume it; `Err` says in plain words
/// why not.
pub fn resumable(file: &[u8]) -> Result<Table, String> {
    let (table, save) = split(file)?;
    let table = table
        .ok_or("it was saved by an older build of the game, which did not keep its map with it")?;
    let (_, save) = crate::saved_labels::unwrap(save)?;
    match game::save::version_of(save) {
        Some(game::save::VERSION) => {}
        Some(_) => return Err("another build of the game saved it".to_owned()),
        None => return Err("it is not a saved game".to_owned()),
    }
    assert!(!save.is_empty(), "a save behind the table");
    assert!(table.settings.slots.iter().any(|s| s.kind.person()), "people");
    Ok(table)
}

/// A person's name as a lobby block carries it: the port's own UTF-8, or an original's one byte
/// a character.
pub fn name_of(sent: &[u8]) -> String {
    let name = std::str::from_utf8(sent)
        .map_or_else(|_| sent.iter().map(|b| char::from(*b)).collect(), str::to_owned);
    assert!(name.is_empty() == sent.is_empty(), "nothing lost");
    assert!(name.len() <= 2 * sent.len(), "a character a byte at most");
    name
}

/// What a resumed game's session takes up from the save beside the world.
pub struct Resumed {
    labels: Option<crate::sim::Labels>,
    remembered: crate::scene::Remembered,
}

impl Resumed {
    /// The saved names and the memory of what the fog hides, into `session`.
    pub fn take_up(self, session: &mut crate::session::Session) {
        // The people here now keep their names: another may sit on a missing person's place.
        let here = session.labels.clone();
        session.labels.extend(self.labels.unwrap_or_default());
        for (player, (name, _)) in here.into_iter().filter(|(_, (name, _))| !name.is_empty()) {
            session.labels.entry(player).or_default().0 = name;
        }
        session.remembered = self.remembered;
        assert!(session.source.is_none(), "a random map's game");
        assert!(session.start.is_empty(), "before a recording takes the start");
    }
}

/// Loads the save in `file` into `world`, built from its table's settings, the players of
/// `people` (a bit each) that had left it back in the game.
pub fn load(
    file: &[u8],
    world: &mut game::world::World<'_>,
    people: u32,
) -> Result<Resumed, String> {
    let (_, save) = split(file)?;
    load_alone(save, world, people)
}

/// [`load`] of a save with no map before it: one the game played alone wrote, as a benchmark
/// goes on from (`--resume` without a window).
pub fn load_alone(
    save: &[u8],
    world: &mut game::world::World<'_>,
    people: u32,
) -> Result<Resumed, String> {
    let (labels, save) = crate::saved_labels::unwrap(save)?;
    let mut remembered = crate::scene::Remembered::new();
    let mut loaded = Err(String::new());
    remembered.load(|table| {
        let read = game::save::load_game_remembering(world, None, save, table);
        let kept = read.as_ref().ok().copied();
        loaded = read.map(|_| ()).map_err(|e| format!("the saved game does not load: {e:?}"));
        kept
    });
    loaded?;
    for player in (1..world.player_count()).filter(|p| people >> p & 1 == 1) {
        world.come_back(player);
    }
    assert_ne!(people, 0, "someone plays");
    assert_eq!(people & 1, 0, "the world is nobody's");
    Ok(Resumed { labels, remembered })
}

/// The word a room compares copies of the file by, where the original compares the header's
/// last: FNV-1a over the whole file, never 0, which stands for a file that is missing.
pub fn checksum(file: &[u8]) -> u32 {
    let mut hash = 0x811c_9dc5_u32;
    for byte in file {
        hash = (hash ^ u32::from(*byte)).wrapping_mul(0x0100_0193);
    }
    let word = hash.max(1);
    assert!(word != 0, "a word that stands for a file");
    word
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::setup::{Extras, Kind, NO_CIVILIZATION, Slot};

    /// A game of four people and two computers, the computers between them, with two people of
    /// the same name.
    pub(crate) fn table() -> Table {
        let kinds = [
            Kind::Human,
            Kind::Computer,
            Kind::Human,
            Kind::Human,
            Kind::Computer,
            Kind::Human,
            Kind::Open,
            Kind::Closed,
        ];
        let slots = core::array::from_fn(|at| {
            let kind = kinds.get(at).copied().unwrap_or(Kind::Closed);
            Slot { kind, civilization: NO_CIVILIZATION, colour: 0, team: 0 }
        });
        let settings = Settings {
            slots,
            map_type: 2,
            map_size: 1,
            epoch_start: 0,
            epoch_end: 13,
            resources: 3,
            victory: true,
            wonders: 0,
            population_limit: 500,
            variant: 1,
            difficulty: 1,
            speed: 1,
            seed: 77,
            extras: Extras::default(),
        };
        let names = ["Ann", "", "Player", "Player", "", "Zoë"];
        let names = core::array::from_fn(|at| names.get(at).map_or("", |n| *n).to_owned());
        Table::new(settings, "Plains", &names)
    }

    fn people(names: &[&str]) -> Vec<Seated> {
        (0u8..).zip(names).map(|(at, n)| (at, (*n).to_owned())).collect()
    }

    /// People are named by the world player they play, which counts the computers between them.
    #[test]
    fn people_are_named_by_their_world_player() {
        let named = [(1, "Ann"), (3, "Player"), (4, "Player"), (6, "Zoë")];
        assert_eq!(table().world_names(), named.map(|(player, name)| (player, name.to_owned())));
    }

    /// The table comes back from in front of a save with the save as it was; a save without
    /// one passes whole, and a cut or damaged front is an error, never a panic.
    #[test]
    fn the_table_rides_in_front_of_a_save() {
        let table = table();
        let file = table.front(b"EELBsave");
        assert_eq!(split(&file), Ok((Some(table), &b"EELBsave"[..])));
        assert_eq!(split(b"EELBsave"), Ok((None, &b"EELBsave"[..])));
        for cut in 4..file.len() - 8 {
            assert!(split(&file[..cut]).is_err(), "cut at {cut}");
        }
        for at in 4..file.len() - 8 {
            let mut damaged = file.clone();
            damaged[at] ^= 0xff;
            let _ = split(&damaged);
        }
        assert!(resumable(&file).is_err(), "no save of the game's behind it");
        assert!(resumable(b"EELBsave").unwrap_err().contains("older build"));
        assert_ne!(checksum(&file), checksum(&file[1..]));
    }

    /// People take the players of their names whatever seats they sit in now; two of one name
    /// take theirs in order; a newcomer takes a place nobody claimed, also one sitting before
    /// its claimant; one person too many is named.
    #[test]
    fn people_find_their_players() {
        let table = table();
        let players = |names: &[&str]| table.players(&people(names));
        assert_eq!(players(&["Ann", "Player", "Player", "Zoë"]), Ok(vec![1, 3, 4, 6]));
        assert_eq!(players(&["Zoë", "Player", "Ann"]), Ok(vec![6, 3, 1]));
        assert_eq!(players(&["New", "Ann", "Zoë"]), Ok(vec![3, 1, 6]), "Player's, missing");
        let five = players(&["Ann", "Player", "Player", "Zoë", "New"]);
        assert_eq!(five, Err("New".to_owned()));
        let seated = table.seated(&people(&["New", "Ann", "Zoë"])).unwrap();
        assert_eq!(seated.names[2], "New");
        assert_eq!(seated.names[3], "Player", "the other still by name");
    }

    /// Who is missing is named, a name two people share among them, and nobody when all came.
    #[test]
    fn the_missing_are_named() {
        let table = table();
        let names: Vec<&str> = table.places().iter().map(|at| table.names[*at].as_str()).collect();
        let everyone: Vec<Seated> = (0u8..).zip(names.iter().map(|n| (*n).to_owned())).collect();
        assert_eq!(table.missing(&everyone), Vec::<&str>::new());
        assert_eq!(table.missing(&everyone[1..]).len(), 1, "one place is empty");
        assert_eq!(table.missing(&[]), names);
        let twice = names.iter().find(|n| names.iter().filter(|m| m == n).count() == 2);
        assert_eq!(table.repeated(), twice.copied());
        let stranger = [(0, "Somebody".to_owned())];
        assert_eq!(table.missing(&stranger), names[1..], "a newcomer takes the first place");
    }
}
