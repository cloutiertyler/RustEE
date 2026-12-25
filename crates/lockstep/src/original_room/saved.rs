//! A saved game chosen in the original's LAN room (`notes/network_transport.md` 3c): the host
//! picks a `.ees` in its file dialog and the room takes the game's players and options from the
//! file's header, as `EELobbyLoadSavedGame` (0067e901) and `EELobbySetupSavedGame` (0067eb62)
//! do. Every person already seated must be one of the saved game's people, by name; each keeps
//! the seat of the saved player of that name, and the other slots take the remaining saved
//! players in order: a computer stays a computer, a person who is not here is kept as an absent
//! slot of that name, which only a joiner of the same name may take (`Room::admit`).

use super::{
    ABSENT, CITIZENS, CLOSED, COLOUR, COMPUTER, GameFile, HUMAN, NAME_BYTES_MAX, OBSERVER, OPEN,
    ROOM_SAVED_GAME, Room, SLOTS, Sink, TEAM,
};

/// A saved player's kinds, as its block holds them (`EEGameOptionsPlayer` `+0`).
pub const SAVED_COMPUTER: u32 = 0;
pub const SAVED_HUMAN: u32 = 1;
pub const SAVED_OBSERVER: u32 = 2;
pub const SAVED_OPEN: u32 = 3;
pub const SAVED_CLOSED: u32 = 4;

/// One of the saved game's first eight player blocks, as the room reads it: the kind, the
/// name as the file holds it (one byte a character), the colour (`+0x24`), team (`+0x28`) and
/// citizens (`+0x2c`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SavedPlayer<'a> {
    pub kind: u32,
    pub name: &'a [u8],
    pub colour: u32,
    pub team: u32,
    pub citizens: u32,
}

/// What the room takes from a saved game's header (`EELobbySetGameOptions` 0067eea4): the
/// eight player blocks and the options, by the game's offsets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SavedGame<'a> {
    pub players: [SavedPlayer<'a>; SLOTS as usize],
    /// `+0x3dc`, `+0x3ec`, `+0x3e0`, `+0x3e4`.
    pub map_size: u32,
    pub resources: u32,
    pub starting_epoch: u32,
    pub ending_epoch: u32,
    /// `+0x3e8`, the game's variant, which the room shows one lower.
    pub variant: u32,
    /// `+0x3f8`, `+0x3d4`, `+0x3f0`, `+0x3f4`.
    pub difficulty: u32,
    pub speed: u32,
    pub unit_limit: u32,
    pub wonders: u32,
    /// `+0x403`, `+0x406`, `+0x401`, `+0x402`, `+0x400`.
    pub reveal: bool,
    pub custom_civilizations: bool,
    pub lock_teams: bool,
    pub lock_speed: bool,
    pub victory: bool,
}

/// Why the room would not take a saved game: the seated person in `slot` is none of its people
/// (0067e9da: the message box names them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotInSavedGame {
    pub slot: u8,
}

/// A saved player plays as a person: a player or an observer.
fn person(kind: u32) -> bool {
    kind == SAVED_HUMAN || kind == SAVED_OBSERVER
}

/// Code page 1252's characters for the bytes 0x80 to 0x9f, as `MultiByteToWideChar` gives them
/// (the five it leaves undefined map to themselves); below and above, a byte is its own
/// character.
const WINDOWS_1252_HIGH: [u16; 32] = [
    0x20ac, 0x0081, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021, 0x02c6, 0x2030, 0x0160, 0x2039,
    0x0152, 0x008d, 0x017d, 0x008f, 0x0090, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014,
    0x02dc, 0x2122, 0x0161, 0x203a, 0x0153, 0x009d, 0x017e, 0x0178,
];

/// The character code page 1252 gives `byte`.
pub fn character(byte: u8) -> u16 {
    let wide = match byte {
        0x80..=0x9f => WINDOWS_1252_HIGH[usize::from(byte - 0x80)],
        other => u16::from(other),
    };
    assert!(wide != 0 || byte == 0, "only a zero is one");
    assert!(!byte.is_ascii() || wide == u16::from(byte), "ASCII is itself");
    wide
}

/// The byte code page 1252 gives `wanted`, a question mark for a character it lacks, as Windows
/// types it into a game that keeps its strings a byte a character.
pub fn narrowed(wanted: char) -> u8 {
    let found = (1..=u8::MAX).find(|byte| u32::from(character(*byte)) == u32::from(wanted));
    let byte = found.unwrap_or(b'?');
    assert!(byte != 0, "no end inside a string");
    assert!(!wanted.is_ascii() || wanted == '\0' || char::from(byte) == wanted, "ASCII is itself");
    byte
}

/// A name as the file holds it, one byte a character, widened to the room's UTF-16 into `out`;
/// returns the bytes written. The lobby's string conversion (`EELobbyToGUIString` 0067eafb)
/// calls `MultiByteToWideChar` (006a1af0) with the C runtime's code page (006a1940 reads it
/// from `setlocale(LC_CTYPE, NULL)`), which startup sets from the language DLL's string 6,
/// "English" in the English game (`setlocale(LC_ALL, ...)` beside the `EEUserInterface`
/// render object's creation): English_United States.1252, so code page 1252 **[sure]**.
pub fn widen(name: &[u8], out: &mut [u8; NAME_BYTES_MAX as usize]) -> usize {
    let characters = name.len().min(out.len() / 2);
    for (at, byte) in name.iter().take(characters).enumerate() {
        out[2 * at..2 * at + 2].copy_from_slice(&character(*byte).to_le_bytes());
    }
    assert!(2 * characters <= out.len(), "within the buffer");
    assert!(characters <= name.len(), "never more than the name");
    2 * characters
}

/// The saved player of a person's (UTF-16) name: the last of that name, as the lobby's map
/// from name to index keeps the last insert (0067ebc2, `FUN_0067f530`).
fn saved_index(saved: &SavedGame<'_>, name: &[u8]) -> Option<u8> {
    let mut found = None;
    let mut wide = [0u8; NAME_BYTES_MAX as usize];
    for (index, player) in (0u8..).zip(&saved.players) {
        let length = widen(player.name, &mut wide);
        if person(player.kind) && name == &wide[..length] {
            found = Some(index);
        }
    }
    assert!(found.is_none_or(|i| i < SLOTS), "one of the eight");
    assert!(found.is_none_or(|i| person(saved.players[usize::from(i)].kind)), "a person");
    found
}

impl Room {
    /// The host takes `saved` as the room's game (`EELobbyLoadSavedGame` 0067e901, then
    /// `EELobbySetupSavedGame` 0067eb62), `seated` being each slot's seated person's name
    /// (UTF-16) and `file` the saved game as the room names it. A seated person whose name is
    /// none of the saved game's people refuses it and nothing changes. Otherwise the game type
    /// becomes the saved game, the file is kept, the options are the game's (each within its
    /// limit, as `SetOption` 0067a244 stores them), each seated person takes the block of its
    /// name, the other slots the remaining blocks in order, and the whole state goes out.
    pub fn load_saved_game(
        &mut self,
        saved: &SavedGame<'_>,
        seated: &[&[u8]; SLOTS as usize],
        file: GameFile,
        sink: &mut dyn Sink,
    ) -> Result<(), NotInSavedGame> {
        assert!(self.host, "the host's file dialog");
        self.check_saved_game(saved, seated)?;
        self.store_option(super::GAME_TYPE, ROOM_SAVED_GAME);
        (self.file, self.file_here) = (Some(file), true);
        self.take_saved_options(saved);
        self.take_saved_players(saved, seated);
        self.count_players(false, sink);
        self.send_game_state(sink);
        assert!(self.plays_file(), "a saved game is a file game");
        assert!(self.slots.iter().all(|s| s.client == 0 || s.options[0] == HUMAN), "seats kept");
        Ok(())
    }

    /// The host chose the scenario `file`: as [`Room::choose_file`], with the options of the
    /// file's own header (`of_file`) shown to everyone, since a file's game takes those and not
    /// the room's (`CreateGame` 0052599b, `SetUpGame` 0052e7c8). The seats stay as they are.
    /// Reveal Map shows off: it acts on a random map alone, whatever a header says (a record's
    /// `+0x501`) **[port: modelled on the saved game's room; NeoEE's own for a scenario is not
    /// read]**.
    pub fn choose_scenario(
        &mut self,
        of_file: &SavedGame<'_>,
        file: GameFile,
        sink: &mut dyn Sink,
    ) {
        assert!(self.host, "the host's file dialog");
        self.take_saved_options(of_file);
        self.store_option(super::REVEAL_MAP, 0);
        self.choose_file(true, file, sink);
        assert!(self.plays_file(), "a scenario is a file game");
        assert_eq!(self.options[usize::from(super::REVEAL_MAP)], 0, "off");
    }

    /// Whether the room may take `saved` (0067e9a8..0067ea3b): every seated person's name
    /// (`seated`, UTF-16, by slot) is one of its people's, else the first slot whose is not.
    pub fn check_saved_game(
        &self,
        saved: &SavedGame<'_>,
        seated: &[&[u8]; SLOTS as usize],
    ) -> Result<(), NotInSavedGame> {
        assert!(self.host, "the host's check");
        for slot in 0..SLOTS {
            let index = usize::from(slot);
            if self.slots[index].options[0] == HUMAN && saved_index(saved, seated[index]).is_none()
            {
                return Err(NotInSavedGame { slot });
            }
        }
        let anyone = self.slots.iter().any(|s| s.options[0] == HUMAN);
        assert!(!anyone || saved.players.iter().any(|p| person(p.kind)), "people to match");
        Ok(())
    }

    /// The options from the saved game's (`EELobbySetGameOptions` 0067eea4). The map type is
    /// the generator the game's map name finds, and a header holds no map name (`+0x3a8` is not
    /// among `EEGameOptions::Save`'s strings, 00525538), so it is the first: the constructor
    /// (00524987) sets it to the empty string, `AssignChecked` (00524b8f) keeps it or, for a
    /// random map, puts generator 0's name in its place, and 0067eea4's index starts at 0 and
    /// stays there when `FindGeneratorIndex` (0066d65e) finds nothing **[sure]**. The
    /// speed is taken only when it is one of the four.
    fn take_saved_options(&mut self, saved: &SavedGame<'_>) {
        use super::{
            CUSTOM_CIVILIZATIONS, DIFFICULTY, ENDING_EPOCH, LOCK_SPEED, LOCK_TEAMS, MAP_SIZE,
            MAP_TYPE, RESOURCES, REVEAL_MAP, SPEED, STARTING_EPOCH, UNIT_LIMIT, VARIANT, VICTORY,
            WONDERS,
        };
        let words = [
            (MAP_TYPE, 0),
            (MAP_SIZE, saved.map_size),
            (RESOURCES, saved.resources),
            (STARTING_EPOCH, saved.starting_epoch),
            (ENDING_EPOCH, saved.ending_epoch),
            (VARIANT, saved.variant.wrapping_sub(1)),
            (DIFFICULTY, saved.difficulty),
        ];
        for (option, value) in words {
            self.store_option(option, value);
        }
        if saved.speed <= 3 {
            self.store_option(SPEED, saved.speed);
        }
        let rest = [
            (UNIT_LIMIT, saved.unit_limit),
            (WONDERS, saved.wonders),
            (REVEAL_MAP, u32::from(saved.reveal)),
            (CUSTOM_CIVILIZATIONS, u32::from(saved.custom_civilizations)),
            (LOCK_TEAMS, u32::from(saved.lock_teams)),
            (LOCK_SPEED, u32::from(saved.lock_speed)),
            (VICTORY, u32::from(saved.victory)),
        ];
        for (option, value) in rest {
            self.store_option(option, value);
        }
        assert_eq!(self.options[usize::from(MAP_TYPE)], 0, "the first generator");
        assert!(self.options[usize::from(SPEED)] < 4, "one of four speeds");
    }

    /// Each seated person takes its saved block, then the other slots the remaining blocks in
    /// order, both sets walked from the lowest (0067ebc2..0067ed4b).
    fn take_saved_players(&mut self, saved: &SavedGame<'_>, seated: &[&[u8]; SLOTS as usize]) {
        let (mut slots_left, mut saved_left) = ([true; SLOTS as usize], [true; SLOTS as usize]);
        for slot in 0..SLOTS {
            let index = usize::from(slot);
            if self.slots[index].options[0] != HUMAN {
                continue;
            }
            let found = saved_index(saved, seated[index]).expect("checked before");
            self.set_saved_slot(slot, &saved.players[usize::from(found)]);
            (saved_left[usize::from(found)], slots_left[index]) = (false, false);
        }
        let slots = (0..SLOTS).filter(|s| slots_left[usize::from(*s)]);
        let blocks = (0..SLOTS).filter(|s| saved_left[usize::from(*s)]);
        for (slot, block) in slots.zip(blocks) {
            self.set_saved_slot(slot, &saved.players[usize::from(block)]);
        }
        assert!(self.slots.iter().all(|s| s.options[0] <= ABSENT), "a state each");
        assert!(self.slots.iter().all(|s| s.client == 0 || s.options[0] == HUMAN), "seats kept");
    }

    /// One slot from a saved block (`EELobbySetSlot` 0067edc6): a computer; a person who is
    /// seated stays (an observer if the block is one), one who is not is kept absent under the
    /// block's name (closed without a name); an open or closed block opens or closes the slot
    /// and stops there. A player's block gives its colour, and any but an observer's its team
    /// and citizens.
    fn set_saved_slot(&mut self, slot: u8, player: &SavedPlayer<'_>) {
        let index = usize::from(slot);
        match player.kind {
            SAVED_COMPUTER => self.slots[index].set_state(COMPUTER),
            SAVED_HUMAN | SAVED_OBSERVER => {
                let observer = u8::from(player.kind == SAVED_OBSERVER);
                if self.slots[index].client != 0 {
                    self.slots[index].options[usize::from(OBSERVER)] = observer;
                } else if player.name.is_empty() {
                    self.slots[index].set_state(CLOSED);
                } else {
                    self.slots[index].set_state(ABSENT);
                    let length = widen(player.name, &mut self.names[index]);
                    self.name_lengths[index] = u8::try_from(length).expect("a short name");
                    self.slots[index].options[usize::from(OBSERVER)] = observer;
                }
            }
            SAVED_OPEN => return self.slots[index].set_state(OPEN),
            SAVED_CLOSED => return self.slots[index].set_state(CLOSED),
            _ => {}
        }
        // The block's words go into the slot's bytes as the original's byte stores keep them.
        let byte = |word: u32| u8::try_from(word & 0xff).expect("a byte");
        if player.kind == SAVED_HUMAN {
            self.slots[index].options[usize::from(COLOUR)] = byte(player.colour);
        }
        if player.kind != SAVED_OBSERVER {
            self.slots[index].options[usize::from(TEAM)] = byte(player.team);
            self.slots[index].options[usize::from(CITIZENS)] = byte(player.citizens);
        }
        assert!(self.slots[index].options[0] <= ABSENT, "a state");
        assert!(self.slots[index].client == 0 || self.slots[index].options[0] == HUMAN, "seated");
    }
}

#[cfg(test)]
mod tests;
