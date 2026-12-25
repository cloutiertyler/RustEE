//! The original's LAN room: Empire Earth's part of a WON lobby game (`WONAPI::EELobbyGame`,
//! `notes/network_transport.md` 3b and 3c). This is what decides the agreed game when the
//! original hosts or joins from "Other Multiplayer": sixteen game options and eight player
//! slots, the rules that keep colours distinct and seats owned, the room's own messages (0x64
//! to 0x6a, the bodies of the lobby's game-data messages), the connecting phase after Start,
//! and the hand-over that turns the room into the game's options (0xa9) and player blocks
//! (0x5b) of [`crate::original_lobby`].
//!
//! Like the rest of the crate it is a state machine with no I/O: what it sends and what it
//! would show go to a [`Sink`]. Bodies are the WON encoding: little-endian, a bool one byte,
//! a string a `u16` count of UTF-16 units and the units.

use crate::original_engine::{Error, Reader, Writer};
use crate::original_lobby::{self, GameOptions, PlayerInformation};

pub mod saved;

pub const OPTIONS: u8 = 16;
/// The slots every original's messages carry.
pub const SLOTS: u8 = 8;
/// The most rows a room seats: the eight, and the two that NeoEE's dreXmod adds in messages of its
/// own (`notes/neoee_host.md` 5.1). A room has them only once it is told so
/// ([`Room::extend`]).
pub const ROWS: u8 = 10;
const _: () = assert!(ROWS > SLOTS && ROWS <= 16, "a block of the game's for every row");
pub const COLOURS: u8 = 16;

/// The game options, by the controls the options panel binds to them (0067ad51).
pub const GAME_TYPE: u8 = 0;
pub const MAP_SIZE: u8 = 1;
pub const MAP_TYPE: u8 = 2;
pub const RESOURCES: u8 = 3;
pub const STARTING_EPOCH: u8 = 4;
pub const ENDING_EPOCH: u8 = 5;
pub const VARIANT: u8 = 6;
pub const DIFFICULTY: u8 = 7;
pub const SPEED: u8 = 8;
pub const UNIT_LIMIT: u8 = 9;
pub const WONDERS: u8 = 10;
pub const REVEAL_MAP: u8 = 11;
pub const CUSTOM_CIVILIZATIONS: u8 = 12;
pub const LOCK_TEAMS: u8 = 13;
pub const LOCK_SPEED: u8 = 14;
pub const VICTORY: u8 = 15;

/// The room's game types (option 0); the hand-over swaps 1 and 2 into the game's numbering.
pub const ROOM_RANDOM_MAP: u32 = 0;
pub const ROOM_SAVED_GAME: u32 = 1;
pub const ROOM_SCENARIO: u32 = 2;
/// The starting epoch that means a random one: the epoch coupling leaves it alone.
pub const RANDOM_EPOCH: u32 = 14;

/// How an option travels (`DAT_0094371c`, filled by 006792e3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    Bool,
    Byte,
    Word,
}

use Width::{Bool, Byte, Word};
pub const WIDTHS: [Width; 16] = [
    Byte, Byte, Byte, Byte, Byte, Byte, Byte, Byte, Byte, Word, Byte, Bool, Bool, Bool, Bool, Bool,
];
/// Each option's values are below its limit (`DAT_009436dc`); option 2's is the number of
/// random-map generators, known only at run time. The unit limit's is NeoEE's 4001
/// (006793a5, `notes/neoee.md` 2) for both games: base 1.13's 1201 would drop the limit of
/// most NeoEE rooms, and a base host never sends one past 1200. The resources and the variant
/// are NeoEE's too, for the same reason: NeoEE's table (006792e3 as patched) takes resources
/// below 7, for its two presets past the base game's five (`game::agreed::NEOEE_PRESETS`), and
/// a variant below the caller's EDI, which at the only call (00678c16) is the room object plus
/// 0x180, a heap address, so every variant a byte reads as positive is kept, for the three past
/// Standard (`game::variant`). With base 1.13's 5 and 2 a port joining a NeoEE room showed a
/// stale choice for either, and a port hosting with NeoEE's lobby scripts could not choose them.
const LIMITS: [u32; 16] = [3, 6, 0, 7, 15, 15, VARIANTS_MAX, 3, 4, UNITS_MAX + 1, 7, 2, 2, 2, 2, 2];
/// The variant's limit as it acts in NeoEE on a byte read signed: every positive one kept,
/// every negative one (sign-extended past any heap address) refused. The host's own choice is
/// held to the same, which its list never passes.
const VARIANTS_MAX: u32 = 0x80;
const _: () = assert!(VARIANTS_MAX == i8::MAX as u32 + 1, "every positive byte");
/// The most units the room's list offers (0067b002 in NeoEE).
pub const UNITS_MAX: u32 = 4000;

/// The limit of `option` (0 for none), with `generators` random-map scripts.
pub fn limit(option: u8, generators: u32) -> u32 {
    if option >= OPTIONS {
        return 0;
    }
    let limit = if option == MAP_TYPE { generators } else { LIMITS[usize::from(option)] };
    assert!(option != UNIT_LIMIT || limit == 4001, "the unit limit runs to 4000");
    assert!(option == MAP_TYPE || limit >= 2, "every fixed option has two values or more");
    limit
}

/// The unit limit's drop-down: entry `index` is `(index + 1) · 50` units (0067b434), and an
/// option shows as `limit / 50 − 1` (0067b0a2).
pub fn unit_limit_from_index(index: u32) -> u32 {
    let limit = (index + 1) * 50;
    assert!(limit >= 50, "the first entry is 50 units");
    assert_eq!(limit % 50, 0, "steps of 50");
    limit
}

pub fn unit_limit_index(limit: u32) -> i32 {
    let index = i32::try_from(limit / 50).expect("a small limit") - 1;
    assert!(index >= -1, "below 50 shows no entry");
    assert!(limit < 50 || unit_limit_from_index(index.unsigned_abs()) <= limit, "rounds down");
    index
}

/// A slot's state (its option 0, `EELobbyPlayerSlot +5`).
pub const OPEN: u8 = 0;
pub const COMPUTER: u8 = 1;
pub const CLOSED: u8 = 2;
pub const HUMAN: u8 = 3;
/// A saved game's player not (yet) here: the slot keeps the name for whoever rejoins.
pub const ABSENT: u8 = 4;
/// A slot's six options (`+5..+10`), by the controls the player panel binds (0068029a).
pub const STATE: u8 = 0;
pub const TEAM: u8 = 1;
pub const COLOUR: u8 = 2;
pub const CITIZENS: u8 = 3;
pub const OBSERVER: u8 = 4;
pub const DOWNLOAD: u8 = 5;
pub const SLOT_OPTIONS: u8 = 6;
/// A name kept for an absent slot, at most.
pub const NAME_BYTES_MAX: u32 = 64;
/// A game file's name, in UTF-16 bytes, at most.
pub const FILE_NAME_BYTES_MAX: u32 = 520;
/// The file-transfer port a game file names when the lobby has none (0067c5b2).
pub const FILE_TRANSFER_PORT: u16 = 0x22b9;

/// The room's game messages (the first byte of a game-data body, 00679cb2).
pub const SYNC_OPTION: u8 = 0x64;
pub const PLAYER_OPTION: u8 = 0x65;
pub const PLAYER_OPTION_REQUEST: u8 = 0x66;
pub const GAME_STATE: u8 = 0x67;
pub const CONNECT_STATUS_TO_HOST: u8 = 0x68;
pub const CONNECT_STATUS: u8 = 0x69;
pub const CANCEL_CONNECT: u8 = 0x6a;

/// Join statuses the host answers (0067984f): no free slot, no absent slot of that name, and
/// the two version checks. 0 admits.
pub const JOIN_FULL: u16 = 2;
pub const JOIN_NOT_IN_SAVED_GAME: u16 = 10000;
pub const JOIN_OTHER_VERSION: u16 = 0x2711;
pub const JOIN_OTHER_NUMBER: u16 = 0x2712;

/// One of the eight player slots (`EELobbyPlayerSlot`, 0x18 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    /// State, team, colour, citizens, observer and download percent, as they travel.
    pub options: [u8; 6],
    /// The seated client's id, 0 for none.
    pub client: u16,
}

impl Slot {
    /// Open and reset (the constructor 0067fea2 and `Reset` 0067fef8).
    pub const EMPTY: Slot = Slot { options: [OPEN, 0, 0, 5, 0, 100], client: 0 };

    /// Option `option`, 0 outside the six (0067ff88).
    pub fn option(&self, option: u8) -> u8 {
        if option >= SLOT_OPTIONS {
            return 0;
        }
        let value = self.options[usize::from(option)];
        assert!(option != STATE || self.client == 0 || value == HUMAN, "seated means human");
        assert!(usize::from(option) < self.options.len(), "one of six");
        value
    }

    /// Team, colour, citizens, observer and download back to their defaults (0067fef8).
    pub fn reset(&mut self) {
        self.options[1..].copy_from_slice(&[0, 0, 5, 0, 100]);
        assert_eq!(self.options[usize::from(CITIZENS)], 5, "the default citizens");
        assert_eq!(self.options[usize::from(DOWNLOAD)], 100, "the file is here");
    }

    /// The state; any but [`HUMAN`] drops the seated client (0067ff5b).
    fn set_state(&mut self, state: u8) {
        self.options[usize::from(STATE)] = state;
        if state != HUMAN {
            self.client = 0;
        }
        assert_eq!(self.options[0], state, "stored");
        assert!(state == HUMAN || self.client == 0, "only a human slot holds a client");
    }

    /// Option 0 goes through the state, and only below 5; the others are stored (0067ffa0).
    fn set_option(&mut self, option: u8, value: u8) {
        assert!(option < SLOT_OPTIONS, "one of six");
        if option == STATE {
            if value < 5 {
                self.set_state(value);
            }
        } else {
            self.options[usize::from(option)] = value;
        }
        assert!(option == STATE || self.options[usize::from(option)] == value, "stored");
    }

    /// Seats `client` (0068001f): state [`HUMAN`].
    fn seat(&mut self, client: u16) {
        assert_ne!(client, 0, "a client");
        self.client = client;
        self.options[usize::from(STATE)] = HUMAN;
        assert_eq!(self.option(STATE), HUMAN, "seated");
    }

    /// Holds a colour: human or absent, and not an observer (0067948e, 0067975a).
    pub fn holds_colour(&self) -> bool {
        let state = self.options[usize::from(STATE)];
        let holds = (state == HUMAN || state == ABSENT) && self.options[usize::from(OBSERVER)] == 0;
        assert!(!holds || state >= HUMAN, "only people hold colours");
        assert!(!holds || self.options[4] == 0, "observers hold none");
        holds
    }

    /// Plays: a human who is not an observer, or a computer (006790c9).
    pub fn plays(&self) -> bool {
        let state = self.options[usize::from(STATE)];
        let plays =
            (state == HUMAN && self.options[usize::from(OBSERVER)] == 0) || state == COMPUTER;
        assert!(!plays || state == HUMAN || state == COMPUTER, "humans and computers play");
        assert!(!plays || state != OPEN, "an open slot does not");
        plays
    }
}

/// Two players are teammates when they share a team other than 0 (0068011f, 00680149).
pub fn teammates(first: u8, second: u8) -> bool {
    let same = second != 0 && second == first;
    assert!(!same || first != 0, "team 0 is nobody's team");
    assert!(!same || first == second, "the same team");
    same
}

/// Where a body goes: to the host (0074ce20), to everyone (0074ce40, the host included, which
/// delivers its own to itself) or to one client (0074ce60).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    Host,
    All,
    Client(u16),
}

/// What the original would show or do outside the room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Option `n` changed, or was refused (component event 0x186de): redraw its control.
    Option(u8),
    /// Slot `n` changed, or a change to it was refused (0x186df): redraw its row.
    Slot(u8),
    /// A client joined (false) or left (true) the local player's team.
    TeamChanged { client: u16, left: bool },
    /// The game's summary changed: the LAN broadcast and details go out again (0074c520).
    SummaryChanged,
    /// The host turned a seated client's slot into another state: it is removed (0074ce80).
    Kick(u16),
    /// A whole game state arrived (0x186e1).
    StateArrived,
    /// A slot is connected or not, for the connecting dialog (0067c668).
    Connected { slot: u8, connected: bool },
    /// The host cancelled the connecting phase (00679d26).
    ConnectCancelled,
    /// A game state named a game file: the joiner starts its transfer ([`Room::start_transfer`]).
    FileNamed,
}

/// Where the room's messages and events go.
pub trait Sink {
    fn send(&mut self, to: To, body: &[u8]);
    fn event(&mut self, event: Event);
}

/// Whether the host's room message `body` takes everyone's Ready back: a game option changed
/// (0067a175), a whole state came (0067a36e) or a row's citizens changed (00679ffc). Each machine
/// clears its own list as it hears one (0074c550, 007dab30), and nothing says so on the wire.
pub fn clears_ready(body: &[u8]) -> bool {
    let clears = match body {
        [SYNC_OPTION, option, ..] => *option < OPTIONS,
        [GAME_STATE, ..] => true,
        [PLAYER_OPTION, _, option, _, ..] => *option == CITIZENS,
        _ => false,
    };
    assert!(!clears || !body.is_empty(), "a message");
    assert!(!clears || body[0] <= GAME_STATE, "one of the room's own");
    clears
}

/// Why the host may not start (006790c9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartProblem {
    /// Everyone who plays is on one team (or nobody plays).
    OneTeam,
}

/// A scenario or saved game the room plays, served over the file-transfer port (00678e2e).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameFile {
    name: [u8; FILE_NAME_BYTES_MAX as usize],
    name_length: u32,
    pub size: u32,
    pub checksum: u32,
    pub port: u16,
}

impl GameFile {
    /// A file named by UTF-16 little-endian `name`.
    pub fn new(name: &[u8], size: u32, checksum: u32, port: u16) -> Result<GameFile, Error> {
        let length = u32::try_from(name.len()).map_err(|_| Error::Text)?;
        if length > FILE_NAME_BYTES_MAX || length % 2 != 0 {
            return Err(Error::Text);
        }
        let mut file = GameFile { name: [0; 520], name_length: length, size, checksum, port };
        file.name[..name.len()].copy_from_slice(name);
        assert_eq!(file.name(), name, "kept");
        assert_eq!(file.name_length % 2, 0, "whole units");
        Ok(file)
    }

    /// The name, UTF-16 little-endian.
    pub fn name(&self) -> &[u8] {
        assert!(self.name_length <= FILE_NAME_BYTES_MAX, "bounded");
        assert_eq!(self.name_length % 2, 0, "whole units");
        &self.name[..crate::index(self.name_length)]
    }
}

/// The room (`EELobbyGame`): its options, its slots and the counts the summary shows.
#[derive(Clone, Debug)]
pub struct Room {
    options: [u32; 16],
    slots: [Slot; ROWS as usize],
    names: [[u8; NAME_BYTES_MAX as usize]; ROWS as usize],
    name_lengths: [u8; ROWS as usize],
    /// How many of the slots the room has: [`SLOTS`], or [`ROWS`].
    rows: u8,
    /// A bit for each row whose state a joiner has heard ([`Room::told`]).
    heard: u16,
    host: bool,
    own: u8,
    generators: u32,
    /// The host's map type when it is past this joiner's list, which the original drops.
    missing_map: Option<u32>,
    /// Humans playing, computers and absent players (`+0x7d`, `+0x7e`, `+0x7f`).
    pub humans: u8,
    pub computers: u8,
    pub absent: u8,
    /// Slots neither computer nor closed (`+0x28`): how many people the game takes.
    pub capacity: u32,
    file: Option<GameFile>,
    /// The game file is on this machine (`+0x7c`).
    pub file_here: bool,
}

impl Room {
    /// A room with options 0, every slot open and reset, as host or as a joiner, with
    /// `generators` random-map scripts. The host plays from slot 0, which nobody else may change
    /// (0067a4e6, 0067748c); a joiner's slot comes with the join reply.
    pub fn new(host: bool, generators: u32) -> Room {
        let mut room = Room {
            options: [0; 16],
            slots: [Slot::EMPTY; ROWS as usize],
            names: [[0; NAME_BYTES_MAX as usize]; ROWS as usize],
            name_lengths: [0; ROWS as usize],
            rows: SLOTS,
            heard: 0,
            host,
            own: if host { 0 } else { 0xff },
            generators,
            missing_map: None,
            humans: 0,
            computers: 0,
            absent: 0,
            capacity: 0,
            file: None,
            file_here: false,
        };
        room.reset_slots();
        assert_eq!(room.capacity, 8, "every slot takes a person");
        assert!(room.slots.iter().all(|slot| slot.client == 0), "nobody seated");
        room
    }

    pub fn host(&self) -> bool {
        self.host
    }

    /// How many rows the room seats: eight, or ten when it has dreXmod's two.
    pub fn rows(&self) -> u8 {
        assert!(self.rows == SLOTS || self.rows == ROWS, "the original's or dreXmod's");
        assert!(usize::from(self.rows) <= self.slots.len(), "a slot a row");
        self.rows
    }

    /// The room has dreXmod's two rows as well, open until somebody sits there.
    pub fn extend(&mut self) {
        if self.rows < ROWS {
            self.rows = ROWS;
            self.capacity += u32::from(ROWS - SLOTS);
        }
        assert_eq!(self.rows(), ROWS, "ten rows");
        assert!(self.capacity <= u32::from(ROWS), "at most every row");
    }

    /// The local player's slot, if seated (0067a33e).
    pub fn own(&self) -> Option<u8> {
        assert!(self.own < ROWS || self.own == 0xff, "a slot or none");
        assert!(!self.host || self.own == 0, "the host plays from slot 0");
        (self.own < self.rows).then_some(self.own)
    }

    /// Seats the host's own client in slot 0.
    pub fn seat_host(&mut self, client: u16) {
        assert!(self.host, "the host's own seat");
        self.slots[0].seat(client);
        self.slots[0].reset();
        self.count_players(false, &mut Discard);
        assert_eq!(self.slots[0].client, client, "seated");
    }

    /// Option `option`, 0 outside the sixteen (00679220).
    pub fn option(&self, option: u8) -> u32 {
        if option >= OPTIONS {
            return 0;
        }
        let value = self.options[usize::from(option)];
        assert!(value < limit(option, self.generators) || option == MAP_TYPE, "within limit");
        assert!(option < OPTIONS, "one of sixteen");
        value
    }

    /// The place in the host's list of the random map it chose, when this joiner's list ends
    /// before it. The original keeps the map it showed before (0067a244 refuses the value) and
    /// at Start generates its first one (`AssignChecked` 00524b8f), another map than the
    /// host's; the port's room can say so instead **[port]**.
    pub fn missing_map(&self) -> Option<u32> {
        let missing = self.missing_map.filter(|_| !self.plays_file());
        assert!(missing.is_none_or(|map| map >= self.generators), "past the list");
        assert!(missing.is_none() || !self.host, "the host has its own maps");
        missing
    }

    /// Whether this room knows what row `index` holds. A host knows every row, and everyone is
    /// told of the eight. A NeoEE host of ten tells a joiner nothing of the two further rows as
    /// they stand when it arrives: only of the people there, and of changes made afterwards
    /// (`notes/neoee_host.md` 5.1). Until then they may hold a computer or be closed.
    pub fn told(&self, index: u8) -> bool {
        assert!(index < 16, "a row's bit");
        self.host || index < SLOTS || self.heard & (1 << index) != 0
    }

    /// A game file is played: a saved game or a scenario (00679212).
    pub fn plays_file(&self) -> bool {
        let file = self.options[usize::from(GAME_TYPE)] != ROOM_RANDOM_MAP;
        assert!(self.options[0] < 3, "a game type");
        assert_eq!(file, self.options[0] != 0, "any type but the random map");
        file
    }

    pub fn file(&self) -> Option<&GameFile> {
        self.file.as_ref()
    }

    /// Slot `index`, none past the room's rows (006791f7).
    pub fn slot(&self, index: u8) -> Option<&Slot> {
        let slot = self.slots.get(usize::from(index)).filter(|_| index < self.rows);
        assert!(slot.is_some() || index >= SLOTS, "eight slots at least");
        assert!(slot.is_none_or(|s| s.client == 0 || s.options[0] == HUMAN), "seated humans");
        slot
    }

    /// The name an absent slot keeps.
    pub fn absent_name(&self, index: u8) -> &[u8] {
        let index = usize::from(index);
        assert!(index < usize::from(ROWS), "a slot");
        assert!(u32::from(self.name_lengths[index]) <= NAME_BYTES_MAX, "bounded");
        &self.names[index][..usize::from(self.name_lengths[index])]
    }

    /// Stores option `option` if below its limit (0067a244).
    fn store_option(&mut self, option: u8, value: u32) {
        if option == MAP_TYPE && !self.host {
            self.missing_map = Some(value).filter(|&map| map >= self.generators);
        }
        if option < OPTIONS && value < limit(option, self.generators) {
            self.options[usize::from(option)] = value;
        }
        assert!(option >= OPTIONS || self.options[usize::from(option)] < 0x10000, "small");
        assert!(self.options[0] < 3, "a game type");
    }

    /// Every slot open, team 0 and 5 citizens, the counts back to a fresh room's (0067914c).
    /// Colours, observers and downloads are left as they were.
    pub fn reset_slots(&mut self) {
        (self.humans, self.computers, self.absent) = (1, 0, 0);
        self.capacity = u32::from(self.rows);
        for (slot, length) in self.slots.iter_mut().zip(&mut self.name_lengths) {
            slot.set_state(OPEN);
            slot.options[usize::from(TEAM)] = 0;
            slot.options[usize::from(CITIZENS)] = 5;
            *length = 0;
        }
        assert!(self.slots.iter().all(|slot| slot.options[0] == OPEN), "all open");
        assert_eq!(self.capacity, u32::from(self.rows), "every slot");
    }

    /// Recounts the slots, as the host only (00679180). With `notify`, a changed capacity
    /// sends the summary again.
    pub fn count_players(&mut self, notify: bool, sink: &mut dyn Sink) {
        if !self.host {
            return;
        }
        let (mut humans, mut computers, mut absent, mut capacity) =
            (0u8, 0u8, 0u8, u32::from(self.rows));
        for slot in &self.slots[..usize::from(self.rows)] {
            let (state, observer) = (slot.options[0], slot.options[usize::from(OBSERVER)]);
            capacity -= u32::from(state == COMPUTER || state == CLOSED);
            humans += u8::from(state == HUMAN && observer == 0);
            computers += u8::from(state == COMPUTER);
            absent += u8::from(state == ABSENT && observer == 0);
        }
        (self.humans, self.computers, self.absent) = (humans, computers, absent);
        if capacity != self.capacity {
            self.capacity = capacity;
            if notify {
                sink.event(Event::SummaryChanged);
            }
        }
        assert!(self.capacity <= u32::from(self.rows), "at most every slot");
        assert!(u32::from(self.humans) + u32::from(self.absent) <= self.capacity, "people fit");
    }
}

/// A sink that drops everything, for recounts the original makes without a summary.
struct Discard;

impl Sink for Discard {
    fn send(&mut self, _: To, _: &[u8]) {}
    fn event(&mut self, _: Event) {}
}

/// Colours (0067948e, 006794d9, 00679721, 0067975a).
impl Room {
    /// The colours held by slots other than `except` (any index past the rows excepts none): human
    /// or absent, not observing, and below 16.
    pub fn taken_colours(&self, except: u8) -> [bool; 16] {
        let mut taken = [false; 16];
        for (index, slot) in (0u8..).zip(&self.slots) {
            let colour = slot.options[usize::from(COLOUR)];
            if index != except && slot.holds_colour() && colour < COLOURS {
                taken[usize::from(colour)] = true;
            }
        }
        assert!(taken.iter().filter(|t| **t).count() <= usize::from(ROWS), "a row each");
        assert!(except >= ROWS || !taken.iter().all(|t| *t), "never all sixteen");
        taken
    }

    /// Nobody holds `colour`, which must be below 16.
    pub fn colour_free(&self, colour: u8) -> bool {
        if colour >= COLOURS {
            return false;
        }
        let free = !self.taken_colours(0xff)[usize::from(colour)];
        assert!(colour < COLOURS, "a colour");
        assert!(!free || self.slots.iter().all(|s| !s.holds_colour() || s.options[2] != colour));
        free
    }

    /// `wanted` if no slot but `except` holds it, else the lowest colour nobody else holds
    /// (0 when all are held).
    pub fn free_colour(&self, except: u8, wanted: u8) -> u8 {
        let taken = self.taken_colours(except);
        if wanted < COLOURS && !taken[usize::from(wanted)] {
            return wanted;
        }
        let free = (0u8..COLOURS).find(|colour| !taken[usize::from(*colour)]).unwrap_or(0);
        assert!(free < COLOURS, "a colour");
        assert!(!taken[usize::from(free)] || taken.iter().all(|t| *t), "free when one is");
        free
    }

    /// Gives each slot that holds a colour one nobody else holds, keeping its own when it can,
    /// in slot order (after a game state names a file).
    pub fn make_colours_distinct(&mut self) {
        for index in 0..self.rows {
            let slot = self.slots[usize::from(index)];
            if slot.holds_colour() {
                let colour = self.free_colour(index, slot.options[usize::from(COLOUR)]);
                self.slots[usize::from(index)].options[usize::from(COLOUR)] = colour;
            }
        }
        let held = self.slots.iter().filter(|s| s.holds_colour());
        assert!(held.clone().count() <= usize::from(self.rows), "a slot each");
        assert!(held.clone().all(|s| s.options[2] < COLOURS), "every colour a real one");
    }
}

/// Options and the start (0067a268, 006790c9, 0067b2b2).
impl Room {
    /// The host sets option `option` to `value` (0067a268): a value at or past the limit is
    /// refused (its control redrawn), an unchanged one does nothing, otherwise it is stored and,
    /// with `send`, broadcast. The starting and ending epochs pull each other: a start after
    /// the end raises the end, an end before the start lowers the start, unless the start is
    /// random. Returns whether it was stored.
    pub fn set_option(&mut self, option: u8, value: u32, send: bool, sink: &mut dyn Sink) -> bool {
        let (mut option, mut value, mut stored) = (option, value, false);
        // Two passes at most: the epoch the first one pulled.
        for _ in 0..2 {
            if option >= OPTIONS {
                return stored;
            }
            if value >= limit(option, self.generators) {
                sink.event(Event::Option(option));
                return stored;
            }
            if self.options[usize::from(option)] == value {
                return stored;
            }
            self.options[usize::from(option)] = value;
            stored = true;
            if send {
                self.send_option(option, sink);
            }
            let (start, end) = (self.options[4], self.options[5]);
            if option == STARTING_EPOCH {
                if end < start && start != RANDOM_EPOCH {
                    self.set_option(ENDING_EPOCH, start, send, sink);
                }
                sink.event(Event::SummaryChanged);
                return stored;
            }
            if option == MAP_TYPE {
                sink.event(Event::SummaryChanged);
            }
            if option != ENDING_EPOCH || start <= end || start == RANDOM_EPOCH {
                return stored;
            }
            (option, value) = (STARTING_EPOCH, end);
        }
        assert!(stored, "two passes store twice");
        assert!(self.options[5] >= self.options[4] || self.options[4] == RANDOM_EPOCH);
        stored
    }

    /// The host changes the game type (0067b2b2, after its file dialog): to a saved game once a
    /// file is chosen, or back to a random map, which reopens the absent slots. The whole state
    /// goes out.
    pub fn set_game_type(&mut self, saved_game: bool, sink: &mut dyn Sink) {
        assert!(self.host, "the host's control");
        if saved_game {
            self.store_option(GAME_TYPE, ROOM_SAVED_GAME);
        } else {
            self.store_option(GAME_TYPE, ROOM_RANDOM_MAP);
            for slot in &mut self.slots {
                if slot.options[0] == ABSENT {
                    slot.set_state(OPEN);
                }
            }
        }
        self.send_game_state(sink);
        assert_eq!(self.plays_file(), saved_game, "the type taken");
        assert!(saved_game || self.slots.iter().all(|s| s.options[0] != ABSENT), "reopened");
    }

    /// The host chooses the game file it plays (0067b2b2 after its file dialog): a scenario
    /// or a saved game, here on the host; the whole state goes out with the file's name, size,
    /// checksum and transfer port.
    pub fn choose_file(&mut self, scenario: bool, file: GameFile, sink: &mut dyn Sink) {
        assert!(self.host, "the host's control");
        let kind = if scenario { ROOM_SCENARIO } else { ROOM_SAVED_GAME };
        self.store_option(GAME_TYPE, kind);
        (self.file, self.file_here) = (Some(file), true);
        self.send_game_state(sink);
        assert!(self.plays_file(), "a file game");
        assert!(self.file.is_some(), "the file kept");
    }

    /// Why the host may not start, if it may not (006790c9): everyone who plays is on the same
    /// team other than 0, or nobody plays. Different teams, or the first player on team 0,
    /// start.
    pub fn start_problem(&self) -> Option<StartProblem> {
        let mut first: Option<u8> = None;
        for slot in self.slots.iter().filter(|slot| slot.plays()) {
            let team = slot.options[usize::from(TEAM)];
            match first {
                None => first = Some(team),
                Some(other) if other != team => return None,
                Some(_) => {}
            }
        }
        let problem = if first == Some(0) { None } else { Some(StartProblem::OneTeam) };
        assert!(first.is_some() || problem.is_some(), "nobody playing never starts");
        assert!(problem.is_none() || first != Some(0), "team 0 starts");
        problem
    }
}

/// Seats, joins and leaving (0067984f, 00679a25, 00679a65, 00679bf7).
impl Room {
    /// The host admits a joiner (0067984f) whose version and number are checked against ours
    /// first: a random map seats it in the first open slot, reset; a game file only in the
    /// first absent slot of its name. Returns the slot, or the join status refusing it.
    ///
    /// The original's host leaves the newcomer in colour 0 (0067fef8), while the newcomer gives
    /// its own slot the lowest colour nobody else holds in its own room alone (00679a65) and
    /// tells nobody, so its host starts everyone in colour 0 unless they choose. The port's
    /// host gives the colour the newcomer gives itself, and the lobby tells the others
    /// (`original_won`'s join) **[port]**.
    pub fn admit(
        &mut self,
        client: u16,
        name: &[u8],
        version: (&[u8], u32),
        ours: (&[u8], u32),
    ) -> Result<u8, u16> {
        assert!(self.host, "the host admits");
        assert_ne!(client, 0, "a client");
        if version.0 != ours.0 {
            return Err(JOIN_OTHER_VERSION);
        }
        if version.1 != ours.1 {
            return Err(JOIN_OTHER_NUMBER);
        }
        let file = self.plays_file();
        let found = (0..self.rows).find(|index| {
            let state = self.slots[usize::from(*index)].options[0];
            if file { state == ABSENT && self.absent_name(*index) == name } else { state == OPEN }
        });
        // The port's own save takes a newcomer in the place of somebody missing.
        let absent = |index: &u8| self.slots[usize::from(*index)].options[0] == ABSENT;
        let found = found.or_else(|| (0..self.rows).find(absent).filter(|_| self.plays_own_save()));
        let Some(index) = found else {
            return Err(if file { JOIN_NOT_IN_SAVED_GAME } else { JOIN_FULL });
        };
        let slot = &mut self.slots[usize::from(index)];
        slot.seat(client);
        if !file {
            slot.reset();
            self.give_free_colour(index);
        }
        assert_eq!(self.slots[usize::from(index)].client, client, "seated");
        assert!(index < self.rows, "a slot");
        Ok(index)
    }

    /// Whether the room's game is a save in the port's own format (`.eesv`), which no original
    /// hosts or opens **[port]**.
    pub fn plays_own_save(&self) -> bool {
        const ENDING: [u8; 10] = *b".\0e\0e\0s\0v\0";
        let own = self.file.is_some_and(|f| f.name().ends_with(&ENDING)) && self.plays_file();
        assert!(!own || self.file.is_some(), "a file");
        assert!(!own || self.plays_file(), "a file game");
        own
    }

    /// Seats `client` in the slot its player record names (00679a25), if the room has it.
    pub fn seat(&mut self, client: u16, slot: u8) -> Option<u8> {
        if client == 0 || slot >= self.rows {
            return None;
        }
        self.slots[usize::from(slot)].seat(client);
        self.heard |= 1 << slot;
        assert_eq!(self.slots[usize::from(slot)].options[0], HUMAN, "seated");
        assert!(slot < self.rows, "a slot");
        Some(slot)
    }

    /// Seats a client a NeoEE host says has just sat down (0x0803): a slot it did not hold yet
    /// is reset (0067fef8, as the host does) and takes the lowest colour nobody holds, unless the
    /// room plays a file, whose people keep the file's. NeoEE sends no colour with a newcomer,
    /// and every start of its rooms recorded on 2026-12-23 has the colours this rule gives, in
    /// the order people sat down **[sure for the rule; its code in dreXmod is not read]**. A base
    /// 1.13 host leaves a newcomer in colour 0 instead: see [`Room::admit`].
    pub fn seat_newcomer(&mut self, client: u16, slot: u8) -> Option<u8> {
        let held = self.slot(slot)?.client == client;
        let index = self.seat(client, slot)?;
        if !held && !self.host && !self.plays_file() {
            self.slots[usize::from(index)].reset();
            self.give_free_colour(index);
        }
        assert!(index < self.rows, "a row of the room");
        assert_eq!(self.slots[usize::from(index)].client, client, "seated");
        Some(index)
    }

    /// Gives row `index` the lowest colour no other row holds.
    fn give_free_colour(&mut self, index: u8) {
        let colour = self.free_colour(index, 0);
        self.slots[usize::from(index)].options[usize::from(COLOUR)] = colour;
        assert!(colour < COLOURS, "a colour");
        assert!(index < self.rows, "a row of the room");
    }

    /// A client left (00679bf7): its slot opens and resets, or in a saved game keeps its name
    /// as an absent player's. The players are recounted, the row redrawn, and the host tells
    /// the connecting dialogs it is gone.
    pub fn left(&mut self, client: u16, slot: u8, name: &[u8], dialog: bool, sink: &mut dyn Sink) {
        if slot >= self.rows || self.slots[usize::from(slot)].client != client || client == 0 {
            return;
        }
        let index = usize::from(slot);
        if self.plays_file() {
            self.slots[index].set_state(ABSENT);
            let kept = name.len().min(NAME_BYTES_MAX as usize);
            self.names[index][..kept].copy_from_slice(&name[..kept]);
            self.name_lengths[index] = u8::try_from(kept).expect("a short name");
        } else {
            self.slots[index].set_state(OPEN);
            self.slots[index].reset();
        }
        self.count_players(false, sink);
        sink.event(Event::Slot(slot));
        if self.host {
            self.broadcast_connect_status(slot, false, dialog, sink);
        }
        assert_eq!(self.slots[index].client, 0, "unseated");
        assert!(self.slots[index].options[0] == OPEN || self.slots[index].options[0] == ABSENT);
    }

    /// The file-transfer progress (00678f88, disassembled): `received` of `total` bytes as a
    /// percent for the local slot's option 5, 100 and the file here when they are equal;
    /// otherwise `fild received`, `fidiv total`, `fmul` by the double 100.0 (0082c8b8) and
    /// `_ftol`, so the quotient's rounding shows: 29 of 100 is 28 **[sure]**. Past the total
    /// it stays below 100 **[port: the original's would pass it]**.
    pub fn transfer_progress(&mut self, received: u32, total: u32) -> u8 {
        if received == total {
            self.file_here = true;
            return 100;
        }
        // `fild` reads the counts as signed words.
        #[allow(clippy::cast_possible_wrap, reason = "fild of a dword, as the original's")]
        let (count, whole) = (f64::from(received as i32), f64::from(total.max(1) as i32));
        #[allow(clippy::cast_possible_truncation, reason = "_ftol truncates toward zero")]
        let percent = (count / whole * 100.0) as i64;
        let percent = u8::try_from(percent.clamp(0, 99)).expect("a percent");
        assert!(percent < 100, "not done");
        // A peer may send more than the total it announced, which is still not done.
        assert!(received != total, "partial");
        percent
    }
}

/// Writing and reading the room's fields in the WON encoding.
fn write_option(w: &mut Writer<'_>, option: u8, value: u32) -> Result<(), Error> {
    let before = w.at;
    match WIDTHS[usize::from(option)] {
        Bool => w.put(&[u8::from(value != 0)])?,
        Byte => w.put(&[value.to_le_bytes()[0]])?,
        Word => w.put(&value.to_le_bytes()[..2])?,
    }
    assert!(w.at - before <= 2, "a bool, a byte or a word");
    assert!(w.at > before, "something written");
    Ok(())
}

/// One option at its width (00679290). A byte or word is read signed, as the original's are,
/// so a value with its top bit set fails the limit and is not stored.
pub(crate) fn read_option(r: &mut Reader<'_>, option: u8) -> Result<u32, Error> {
    let before = r.at;
    let value = match WIDTHS[usize::from(option)] {
        Bool => u32::from(r.u8()? != 0),
        Byte => signed(i32::from(i8::from_le_bytes([r.u8()?]))),
        Word => signed(i32::from(i16::from_le_bytes(r.u16()?.to_le_bytes()))),
    };
    assert!(r.at - before <= 2, "a bool, a byte or a word");
    assert!(r.at > before, "something read");
    Ok(value)
}

/// A sign-extended value as the unsigned word the original compares with a limit.
fn signed(value: i32) -> u32 {
    let word = u32::from_le_bytes(value.to_le_bytes());
    assert_eq!(word >= 0x8000_0000, value < 0, "the sign carried into the top bit");
    assert_eq!(word & 0x7fff, u32::from_le_bytes(value.to_le_bytes()) & 0x7fff, "low bits");
    word
}

/// A WON string: a `u16` count of UTF-16 units, then the units (`name` is their bytes).
fn write_wide(w: &mut Writer<'_>, name: &[u8]) -> Result<(), Error> {
    let units = u16::try_from(name.len() / 2).map_err(|_| Error::Text)?;
    assert_eq!(name.len() % 2, 0, "whole units");
    w.put(&units.to_le_bytes())?;
    w.put(name)?;
    assert!(w.at >= 2, "the count is in");
    Ok(())
}

fn read_wide<'a>(r: &mut Reader<'a>) -> Result<&'a [u8], Error> {
    let units = r.u16()?;
    let name = r.take(u32::from(units) * 2)?;
    assert_eq!(name.len(), usize::from(units) * 2, "two bytes a unit");
    assert!(name.len() % 2 == 0, "whole units");
    Ok(name)
}

/// The game file in a state (00678e2e, read 00678e90): name, size, checksum, the port.
fn write_file(w: &mut Writer<'_>, file: Option<&GameFile>) -> Result<(), Error> {
    let before = w.at;
    let (name, size, checksum, port) = match file {
        Some(file) => (file.name(), file.size, file.checksum, file.port),
        None => (&[][..], 0, 0, FILE_TRANSFER_PORT),
    };
    write_wide(w, name)?;
    w.put(&size.to_le_bytes())?;
    w.put(&checksum.to_le_bytes())?;
    w.put(&port.to_le_bytes())?;
    assert_eq!(w.at - before, 12 + u32::try_from(name.len()).expect("short"), "the fields");
    assert!(w.at > before, "written");
    Ok(())
}

fn read_file(r: &mut Reader<'_>) -> Result<GameFile, Error> {
    let before = r.at;
    let name = read_wide(r)?;
    let (size, checksum, port) = (r.u32()?, r.u32()?, r.u16()?);
    let file = GameFile::new(name, size, checksum, port)?;
    assert_eq!(r.at - before, 12 + u32::try_from(name.len()).expect("short"), "the fields");
    assert_eq!(file.name(), name, "kept");
    Ok(file)
}

/// The messages (0067a1dd, 0067a43b, 006799d9, 00679da7, 00679e10, 00679e79, 0067a4e6).
impl Room {
    /// 0x64: one option, broadcast by the host.
    pub fn send_option(&self, option: u8, sink: &mut dyn Sink) {
        assert!(option < OPTIONS, "an option");
        let mut body = [0u8; 4];
        let mut w = Writer { bytes: &mut body, at: 0 };
        w.put(&[SYNC_OPTION, option]).expect("sized");
        write_option(&mut w, option, self.options[usize::from(option)]).expect("sized");
        let length = crate::index(w.at);
        assert!((3..=4).contains(&length), "type, option and value");
        sink.send(To::All, &body[..length]);
    }

    /// The options and the eight slots' six bytes, each seated human's client id after its
    /// bytes when `ids`, then the game file when one is played: 0x67's fields (0067a43b) or,
    /// without ids, a join reply's (006799d9).
    pub fn write_state(&self, ids: bool, out: &mut [u8]) -> Result<u32, Error> {
        let mut w = Writer { bytes: out, at: 0 };
        for option in 0..OPTIONS {
            write_option(&mut w, option, self.options[usize::from(option)])?;
        }
        for slot in &self.slots[..usize::from(SLOTS)] {
            w.put(&slot.options)?;
            if ids && slot.options[0] == HUMAN {
                w.put(&slot.client.to_le_bytes())?;
            }
        }
        if self.plays_file() {
            write_file(&mut w, self.file.as_ref())?;
        }
        assert!(w.at >= 16 + 48, "the options and the slots");
        assert!(crate::index(w.at) <= w.bytes.len(), "within the buffer");
        Ok(w.at)
    }

    /// 0x67: the whole state to everyone.
    pub fn send_game_state(&self, sink: &mut dyn Sink) {
        let mut body = [0u8; 700];
        body[0] = GAME_STATE;
        let length = self.write_state(true, &mut body[1..]).expect("sized") + 1;
        assert!(length > 64, "the state");
        assert_eq!(body[0], GAME_STATE, "its type");
        sink.send(To::All, &body[..crate::index(length)]);
    }

    /// 0x69 from the host, slot and flag, while its connecting dialog is open (00679da7).
    pub fn broadcast_connect_status(&self, slot: u8, on: bool, dialog: bool, sink: &mut dyn Sink) {
        assert!(self.host, "the host relays");
        assert!(slot < self.rows, "a slot");
        if dialog {
            sink.send(To::All, &[CONNECT_STATUS, slot, u8::from(on)]);
        }
    }

    /// 0x68 to the host: this client's slot and whether it reached the game (00679e10).
    pub fn send_connect_status(&self, connected: bool, sink: &mut dyn Sink) {
        let slot = self.own().unwrap_or(0xff);
        assert!(!self.host, "a client reports");
        assert!(slot < self.rows || slot == 0xff, "its slot or none");
        sink.send(To::Host, &[CONNECT_STATUS_TO_HOST, slot, u8::from(connected)]);
    }

    /// 0x6a to everyone: the host gives up the connecting phase (00679e79).
    pub fn send_cancel_connect(&self, sink: &mut dyn Sink) {
        assert!(self.host, "the host cancels");
        assert!(self.own == 0, "from slot 0");
        sink.send(To::All, &[CANCEL_CONNECT]);
    }

    /// The local player changes option `option` of slot `index` (0067a4e6). The state is the
    /// host's alone, and never slot 0's (a seated client is removed); team, colour, observer and
    /// download are the slot's own player's, or the host's for a slot without a person;
    /// citizens and anything else the host's. A colour must be free. The host broadcasts 0x65
    /// (and applies it when it returns to itself); a client asks with 0x66. A refusal redraws
    /// the row. Returns whether it went out.
    pub fn change_player_option(
        &self,
        index: u8,
        option: u8,
        value: u8,
        sink: &mut dyn Sink,
    ) -> bool {
        let Some(slot) = self.slot(index) else { return false };
        if slot.option(option) == value {
            return false;
        }
        let own_option = matches!(option, TEAM | COLOUR | OBSERVER | DOWNLOAD);
        let mut allowed = self.host;
        if option == STATE {
            allowed = self.host && index != 0;
            if allowed && slot.client != 0 {
                sink.event(Event::Kick(slot.client));
            }
        } else if own_option {
            let person = slot.options[0] == HUMAN;
            allowed = self.own() == Some(index) || (self.host && !person);
        }
        if option == COLOUR && allowed {
            allowed = self.colour_free(value);
        }
        if !allowed {
            sink.event(Event::Slot(index));
            return false;
        }
        if own_option && !self.host {
            sink.send(To::Host, &[PLAYER_OPTION_REQUEST, option, value]);
        } else {
            sink.send(To::All, &[PLAYER_OPTION, index, option, value]);
        }
        assert!(self.host || own_option, "a client asks only for its own options");
        assert!(option != STATE || index != 0, "slot 0 stays the host's");
        true
    }
}

/// Receiving (00679cb2 and the handlers it calls).
impl Room {
    /// A game-data body from client `from` (the host's own count as its client's), whose
    /// player record names slot `from_slot`. `seated(id)` says whether a client of that id is in
    /// the room with a player record, for the ids a game state names; `dialog` whether the
    /// connecting dialog is open. Types other than 0x64 to 0x6a are not the room's.
    pub fn receive(
        &mut self,
        from: (u16, u8),
        body: &[u8],
        ctx: Context<'_>,
        sink: &mut dyn Sink,
    ) -> Result<(), Error> {
        let Some((&kind, fields)) = body.split_first() else { return Err(Error::Truncated) };
        let mut r = Reader { bytes: fields, at: 0 };
        match kind {
            SYNC_OPTION => self.receive_option(&mut r, sink)?,
            PLAYER_OPTION => self.apply_player_option(&mut r, sink)?,
            PLAYER_OPTION_REQUEST => self.answer_request(from, &mut r, sink)?,
            GAME_STATE => self.receive_state(&mut r, ctx.seated, sink)?,
            CONNECT_STATUS_TO_HOST | CONNECT_STATUS => {
                let (slot, connected) = (r.u8()?, r.u8()? != 0);
                if kind == CONNECT_STATUS {
                    sink.event(Event::Connected { slot, connected });
                } else if self.host
                    && self.slot(slot).is_some_and(|s| s.client == from.0 && from.0 != 0)
                {
                    self.broadcast_connect_status(slot, connected, ctx.dialog, sink);
                }
            }
            CANCEL_CONNECT => {
                if ctx.dialog && !self.host {
                    sink.event(Event::ConnectCancelled);
                }
            }
            _ => return Err(Error::Kind),
        }
        // What follows the fields is left unread, as `HandleGameState` (0067a36e) leaves it.
        assert!(crate::index(r.at) <= fields.len(), "within the body");
        assert!((SYNC_OPTION..=CANCEL_CONNECT).contains(&kind), "one of the room's");
        Ok(())
    }

    /// 0x64 (0067a175): one option at its width, stored if below its limit.
    fn receive_option(&mut self, r: &mut Reader<'_>, sink: &mut dyn Sink) -> Result<(), Error> {
        let option = r.u8()?;
        if option >= OPTIONS {
            return Err(Error::Kind);
        }
        let value = read_option(r, option)?;
        self.store_option(option, value);
        sink.event(Event::Option(option));
        assert!(option < OPTIONS, "an option");
        assert!(self.options[0] < 3, "a game type");
        Ok(())
    }

    /// 0x66 at the host (00679ec1): the sender may change only its own slot's team, observer
    /// and download, and its colour if free. Granted, 0x65 goes to everyone; refused, 0x65
    /// with the slot's current value goes back to the sender alone.
    fn answer_request(
        &mut self,
        from: (u16, u8),
        r: &mut Reader<'_>,
        sink: &mut dyn Sink,
    ) -> Result<(), Error> {
        let (option, value) = (r.u8()?, r.u8()?);
        let (client, index) = from;
        let Some(slot) = self.slot(index).copied() else { return Ok(()) };
        if !self.host || client == 0 || slot.client != client {
            return Ok(());
        }
        let granted = match option {
            TEAM | OBSERVER | DOWNLOAD => true,
            COLOUR => self.colour_free(value),
            _ => false,
        };
        let sent = if granted { value } else { slot.option(option) };
        let to = if granted { To::All } else { To::Client(client) };
        sink.send(to, &[PLAYER_OPTION, index, option, sent]);
        assert!(self.host, "the host answers");
        assert!(granted || option != TEAM, "a team is always granted");
        Ok(())
    }

    /// 0x65 (00679ffc): a slot's option changes. A team change of another seated player to or
    /// from the local player's team is announced; clearing the observer box takes a free colour.
    /// A state or observer change recounts the players.
    fn apply_player_option(
        &mut self,
        r: &mut Reader<'_>,
        sink: &mut dyn Sink,
    ) -> Result<(), Error> {
        let (index, option, value) = (r.u8()?, r.u8()?, r.u8()?);
        // NeoEE's host of ten rows sends dreXmod's two by this same message (seen live,
        // 2026-12-23: `65 08 00 01` for a computer in row 9), so the first one says it has them.
        if !self.host && (SLOTS..ROWS).contains(&index) {
            self.extend();
        }
        if index < self.rows && option == STATE {
            self.heard |= 1 << index;
        }
        if index < self.rows && option < SLOT_OPTIONS {
            let slot = self.slots[usize::from(index)];
            let own_team = self.own().map_or(0xff, |own| self.slots[usize::from(own)].options[1]);
            if option == TEAM && slot.client != 0 && self.own() != Some(index) {
                let old = slot.options[usize::from(TEAM)];
                if own_team != 0 && old != value && (old == own_team || value == own_team) {
                    sink.event(Event::TeamChanged { client: slot.client, left: old == own_team });
                }
            } else if option == OBSERVER && value == 0 {
                let colour = self.free_colour(index, slot.options[usize::from(COLOUR)]);
                self.slots[usize::from(index)].options[usize::from(COLOUR)] = colour;
            }
            self.slots[usize::from(index)].set_option(option, value);
            if option == STATE || option == OBSERVER {
                self.count_players(true, sink);
            }
        }
        sink.event(Event::Slot(index));
        assert!(
            index >= self.rows || option >= SLOT_OPTIONS || option == STATE || {
                self.slots[usize::from(index)].options[usize::from(option)] == value
            }
        );
        assert!(self.capacity <= u32::from(self.rows), "a count of slots");
        Ok(())
    }

    /// 0x67 (0067a36e): the options and slots; a human slot's client id must be seated in the
    /// room or the slot opens. With a game file, the file is read, its transfer starts and the
    /// colours are made distinct. The host recounts and sends the summary again.
    fn receive_state(
        &mut self,
        r: &mut Reader<'_>,
        seated: &dyn Fn(u16) -> bool,
        sink: &mut dyn Sink,
    ) -> Result<(), Error> {
        let mut next = self.clone();
        for option in 0..OPTIONS {
            let value = read_option(r, option)?;
            next.store_option(option, value);
        }
        for slot in &mut next.slots[..usize::from(SLOTS)] {
            slot.options.copy_from_slice(r.take(6)?);
            if slot.options[0] != HUMAN {
                slot.client = 0;
                continue;
            }
            let id = r.u16()?;
            if id != 0 && seated(id) { slot.seat(id) } else { slot.set_state(OPEN) }
        }
        if next.plays_file() {
            next.file = Some(read_file(r)?);
            next.make_colours_distinct();
            sink.event(Event::FileNamed);
        }
        *self = next;
        sink.event(Event::StateArrived);
        if self.host {
            self.count_players(false, sink);
            sink.event(Event::SummaryChanged);
        }
        assert!(self.slots.iter().all(|s| s.client == 0 || s.options[0] == HUMAN), "seated");
        assert!(!self.plays_file() || self.file.is_some(), "a file with a file game");
        Ok(())
    }

    /// A join reply at the joiner (00679a65): the options, the eight slots and the file, then
    /// each client already in the room seated in the slot its record names (`members`, id and
    /// slot), and the joiner's own slot `own` given the lowest colour nobody else holds.
    /// Returns whether a file must be fetched (the transfer starts).
    pub fn accept_reply(
        &mut self,
        fields: &[u8],
        members: &[(u16, u8)],
        own: u8,
    ) -> Result<bool, Error> {
        let mut r = Reader { bytes: fields, at: 0 };
        let mut next = self.clone();
        for option in 0..OPTIONS {
            let value = read_option(&mut r, option)?;
            next.store_option(option, value);
        }
        for slot in &mut next.slots[..usize::from(SLOTS)] {
            slot.options.copy_from_slice(r.take(6)?);
            slot.client = 0;
        }
        if next.plays_file() {
            next.file = Some(read_file(&mut r)?);
        }
        assert!(crate::index(r.at) <= fields.len(), "what follows is left unread");
        // A NeoEE host of ten seats people in dreXmod's two rows by the same records.
        let past = |slot: u8| (SLOTS..ROWS).contains(&slot);
        if past(own) || members.iter().any(|&(client, slot)| client != 0 && past(slot)) {
            next.extend();
        }
        for &(client, slot) in members {
            next.seat(client, slot);
        }
        next.own = if own < next.rows { own } else { 0xff };
        // The reply says nothing of the teams and colours of rows 9 and 10. Their people get the
        // colours they were given when they sat down, if nobody has changed one since: the lowest
        // free one each, in the order they came, which is their ids' **[port]**.
        let mut last = 0u16;
        for _ in SLOTS..ROWS {
            let others = members.iter().filter(|m| past(m.1) && m.1 != own && m.0 > last);
            let Some(&(client, slot)) = others.min_by_key(|m| m.0) else { break };
            next.give_free_colour(slot);
            last = client;
        }
        if let Some(own) = next.own() {
            next.give_free_colour(own);
        }
        *self = next;
        assert!(!self.host, "a joiner's reply");
        assert!(self.slots.iter().all(|s| s.client == 0 || s.options[0] == HUMAN), "seated");
        Ok(self.plays_file())
    }

    /// The download percent a joiner starts at (00678fe0): 100 when the file is already here,
    /// else 0 while it downloads. The host never fetches.
    pub fn start_transfer(&mut self, file_here: bool) -> Option<u8> {
        if self.host {
            return None;
        }
        self.file_here = file_here;
        let percent = if file_here { 100 } else { 0 };
        assert!(!self.host, "joiners fetch");
        assert!(percent == 0 || percent == 100, "here or not");
        Some(percent)
    }

    /// Whether the local player may say it is ready (`EELobbyGame` slot 10, 0067908f): not
    /// while the room plays a file that is not here yet.
    pub fn may_be_ready(&self) -> bool {
        let may = !self.plays_file() || self.file_here;
        assert!(may || self.plays_file(), "only a file game waits");
        assert!(may || !self.file_here, "a missing file holds it");
        may
    }
}

/// What a received body needs from outside the room.
#[derive(Clone, Copy)]
pub struct Context<'a> {
    /// A client of this id is in the room with a player record.
    pub seated: &'a dyn Fn(u16) -> bool,
    /// The connecting dialog is open.
    pub dialog: bool,
}

/// The hand-over: the room becomes the game's options and player blocks when the host starts
/// (0067d925, 0067d613, 0067d57f). Each peer does it from its own copy of the room.
impl Room {
    /// The game's options (0067d925) over `base`, the options the game held before, which
    /// keep what the room does not set (record, the unapplied byte). `map` is the random-map
    /// generator option 2 names, or the game file's name. Cheats are off. Room game types 1
    /// and 2 become the game's saved game (2) and scenario (1).
    pub fn game_options<'a>(&self, base: GameOptions<'a>, map: &'a [u8]) -> GameOptions<'a> {
        let o = |option: u8| self.option(option);
        let mut game = base;
        game.cheats = 0;
        game.game_type = match o(GAME_TYPE) {
            ROOM_RANDOM_MAP => original_lobby::GAME_RANDOM_MAP,
            ROOM_SAVED_GAME => original_lobby::GAME_SAVED,
            ROOM_SCENARIO => original_lobby::GAME_SCENARIO,
            _ => base.game_type,
        };
        game.map_size = if o(MAP_SIZE) <= 5 { o(MAP_SIZE) } else { base.map_size };
        game.map = map;
        game.resources = o(RESOURCES);
        game.starting_epoch = o(STARTING_EPOCH);
        game.ending_epoch = o(ENDING_EPOCH);
        game.variant = o(VARIANT) + 1;
        game.difficulty = o(DIFFICULTY);
        game.speed = if o(SPEED) <= 3 { o(SPEED) } else { base.speed };
        game.unit_limit = o(UNIT_LIMIT);
        game.wonders = o(WONDERS);
        let flag = |option: u8| u8::from(o(option) != 0);
        game.reveal = flag(REVEAL_MAP);
        game.custom_civilizations = flag(CUSTOM_CIVILIZATIONS);
        game.lock_teams = flag(LOCK_TEAMS);
        game.lock_speed = flag(LOCK_SPEED);
        game.victory = flag(VICTORY);
        assert!(game.variant >= 1, "the room's variants are the game's 1 and 2");
        assert_eq!(game.cheats, 0, "no cheats from the room");
        game
    }

    /// Lobby block `index` of sixteen (0067d57f with 0067d613): slots beyond the room's rows, open
    /// and closed slots are closed blocks; a computer is a computer with its team and citizens
    /// and colour 0; a human is a human (an observer kind 2, with no colour, team or citizens)
    /// with `name`; an absent slot keeps the open block's kind. The local slot's block has its
    /// first flag byte set, and a file game copies each kind into the saved kind.
    pub fn player_block<'a>(&self, index: u8, name: &'a [u8]) -> PlayerInformation<'a> {
        let mut block = PlayerInformation {
            index: u32::from(index),
            kind: original_lobby::BLOCK_OPEN,
            saved_kind: original_lobby::BLOCK_OPEN,
            name: b"",
            unread: 0,
            colour: 0,
            team: 0,
            citizens: 0,
            ready: u8::from(self.own() == Some(index)),
            local: 0,
            last: 1,
        };
        match self.slot(index).map(|slot| (slot, slot.options[0])) {
            None | Some((_, OPEN | CLOSED)) => block.kind = original_lobby::BLOCK_CLOSED,
            Some((slot, state)) => {
                if state == COMPUTER {
                    block.kind = original_lobby::BLOCK_COMPUTER;
                } else if state == HUMAN {
                    block.kind = 1 + u32::from(slot.options[usize::from(OBSERVER)] != 0);
                    block.name = name;
                }
                block.last = 0;
                if block.kind == original_lobby::BLOCK_HUMAN {
                    block.colour = u32::from(slot.options[usize::from(COLOUR)]);
                }
                if block.kind != 2 {
                    block.team = u32::from(slot.options[usize::from(TEAM)]);
                    block.citizens = u32::from(slot.options[usize::from(CITIZENS)]);
                }
            }
        }
        if self.plays_file() {
            block.saved_kind = block.kind;
        }
        assert!(block.index < 16, "one of sixteen blocks");
        assert!(block.kind <= 4, "a block kind");
        block
    }
}

/// A row of the connecting dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connection {
    Waiting,
    Connected,
    Failed,
}

/// The connecting dialog after Start (`EELobbyConnectDialog`, 0067748c, 006776b5): one row
/// per human slot, the host's (slot 0) connected from the start, the others waiting until
/// the host relays their 0x68. It ends with success when every row is connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConnectPhase {
    rows: [Option<Connection>; ROWS as usize],
}

impl ConnectPhase {
    /// The rows for `room`'s human slots, and whether every one is already connected (a host
    /// alone with computers needs no dialog).
    pub fn begin(room: &Room) -> (ConnectPhase, bool) {
        let mut rows = [None; ROWS as usize];
        for (index, row) in (0u8..).zip(&mut rows) {
            if room.slot(index).is_some_and(|slot| slot.options[0] == HUMAN) {
                *row = Some(if index == 0 { Connection::Connected } else { Connection::Waiting });
            }
        }
        let phase = ConnectPhase { rows };
        let done = phase.done();
        assert!(rows.iter().flatten().count() <= usize::from(ROWS), "a row each");
        assert!(rows[1..].iter().flatten().all(|r| *r == Connection::Waiting), "others wait");
        (phase, done)
    }

    pub fn row(&self, slot: u8) -> Option<Connection> {
        assert!(slot < ROWS, "a slot");
        assert!(self.rows.len() == usize::from(ROWS), "every row");
        self.rows[usize::from(slot)]
    }

    /// Slot `slot` is connected or failed (006776b5); returns whether all are connected.
    pub fn set(&mut self, slot: u8, connected: bool) -> bool {
        if let Some(row) = self.rows.get_mut(usize::from(slot)).and_then(Option::as_mut) {
            *row = if connected { Connection::Connected } else { Connection::Failed };
        }
        let done = self.done();
        assert!(!done || self.rows.iter().flatten().all(|r| *r == Connection::Connected));
        assert!(done || self.rows.iter().flatten().any(|r| *r != Connection::Connected));
        done
    }

    fn done(&self) -> bool {
        let done = self.rows.iter().flatten().all(|row| *row == Connection::Connected);
        assert!(self.rows.len() == usize::from(ROWS), "every row");
        assert!(done || self.rows.iter().any(Option::is_some), "an empty dialog is done");
        done
    }
}

impl core::fmt::Debug for Context<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Context").field("dialog", &self.dialog).finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    /// Records what the room sends and shows.
    #[derive(Default)]
    struct Record {
        sent: Vec<(To, Vec<u8>)>,
        events: Vec<Event>,
    }

    impl Sink for Record {
        fn send(&mut self, to: To, body: &[u8]) {
            self.sent.push((to, body.to_vec()));
        }
        fn event(&mut self, event: Event) {
            self.events.push(event);
        }
    }

    const NOBODY: Context<'static> = Context { seated: &|_| false, dialog: false };
    const VERSION: (&[u8], u32) = (b"1.13", 0x113);

    /// A host with clients 1 (itself), 2 and 3 seated in slots 0 to 2, and a computer in 3.
    fn hosted() -> Room {
        let mut room = Room::new(true, 20);
        room.seat_host(1);
        assert_eq!(room.admit(2, b"Two", VERSION, VERSION), Ok(1));
        assert_eq!(room.admit(3, b"Three", VERSION, VERSION), Ok(2));
        room.slots[3].set_option(STATE, COMPUTER);
        room
    }

    /// Each option travels at its width and reads back signed, so a byte or word with its top
    /// bit set fails the limit and is dropped, as the original's signed reads make it.
    #[test]
    fn options_travel_at_their_widths() {
        let mut room = Room::new(true, 20);
        let mut sink = Record::default();
        assert!(room.set_option(UNIT_LIMIT, 600, true, &mut sink));
        assert!(room.set_option(REVEAL_MAP, 1, true, &mut sink));
        assert!(room.set_option(MAP_TYPE, 19, true, &mut sink));
        assert_eq!(sink.sent[0], (To::All, std::vec![0x64, 9, 0x58, 0x02]));
        assert_eq!(sink.sent[1], (To::All, std::vec![0x64, 11, 1]));
        assert_eq!(sink.sent[2], (To::All, std::vec![0x64, 2, 19]));
        let mut client = Room::new(false, 20);
        for (_, body) in &sink.sent {
            client.receive((1, 0), body, NOBODY, &mut Record::default()).unwrap();
        }
        assert_eq!((client.option(9), client.option(11), client.option(2)), (600, 1, 19));
        client.receive((1, 0), &[0x64, 1, 0x85], NOBODY, &mut Record::default()).unwrap();
        assert_eq!(client.option(MAP_SIZE), 0, "a signed 0x85 is past the limit");
        let short = client.receive((1, 0), &[0x64, 9, 1], NOBODY, &mut Record::default());
        assert_eq!(short, Err(Error::Truncated), "a word needs two bytes");
        assert_eq!(unit_limit_from_index(11), 600);
        assert_eq!(unit_limit_index(600), 11);
    }

    /// A host's map type past the joiner's list leaves the option as it was, as the original
    /// does, but the room knows which it lacks: until the host picks another, or a game file.
    #[test]
    fn a_map_type_past_the_list_is_missing() {
        let mut client = Room::new(false, 7);
        let mut sink = Record::default();
        for (map, shown, missing) in [(3u8, 3, None), (13, 3, Some(13)), (6, 6, None)] {
            client.receive((1, 0), &[0x64, MAP_TYPE, map], NOBODY, &mut sink).unwrap();
            assert_eq!((client.option(MAP_TYPE), client.missing_map()), (shown, missing));
        }
        client.receive((1, 0), &[0x64, MAP_TYPE, 13], NOBODY, &mut sink).unwrap();
        client.receive((1, 0), &[0x64, GAME_TYPE, 1], NOBODY, &mut sink).unwrap();
        assert!(client.plays_file(), "a game file");
        assert_eq!(client.missing_map(), None, "its map comes with it");
        let mut host = Room::new(true, 7);
        assert!(!host.set_option(MAP_TYPE, 13, true, &mut sink), "the host has its own list");
        assert_eq!(host.missing_map(), None);
    }

    /// A NeoEE room's choices past the base game's lists are kept, as NeoEE's patched table
    /// keeps them (006792e3): Unlimited (5) and NoResources (6) resources, and the variants
    /// past Standard; resources of 7 or more and a variant a byte reads as negative are not.
    /// The host may choose them too.
    #[test]
    fn neoees_resources_and_variants_are_kept() {
        let mut client = Room::new(false, 20);
        let mut sink = Record::default();
        for (option, value, kept) in [
            (RESOURCES, 5u8, 5u8),
            (RESOURCES, 6, 6),
            (RESOURCES, 7, 6),
            (VARIANT, 4, 4),
            (VARIANT, 0x7f, 0x7f),
            (VARIANT, 0x80, 0x7f),
        ] {
            client.receive((1, 0), &[0x64, option, value], NOBODY, &mut sink).unwrap();
            assert_eq!(client.option(option), u32::from(kept), "option {option} sent {value}");
        }
        let mut host = Room::new(true, 20);
        assert!(host.set_option(RESOURCES, 5, true, &mut sink), "Unlimited");
        assert!(
            host.set_option(VARIANT, 3, true, &mut sink),
            "DeathMatch, counted from Tournament"
        );
        assert!(!host.set_option(RESOURCES, 7, true, &mut sink), "past the list");
        assert!(!host.set_option(VARIANT, 0x80, true, &mut sink), "not a positive byte");
        assert_eq!((limit(RESOURCES, 20), limit(VARIANT, 20)), (7, 0x80));
    }

    /// A value at the limit is refused with a redraw; the epochs pull each other, but a random
    /// start (14) pulls nothing.
    #[test]
    fn the_epochs_pull_each_other() {
        let mut room = Room::new(true, 20);
        let mut sink = Record::default();
        assert!(!room.set_option(STARTING_EPOCH, 15, true, &mut sink));
        assert_eq!(sink.events, [Event::Option(STARTING_EPOCH)]);
        assert!(room.set_option(STARTING_EPOCH, 6, true, &mut sink));
        assert_eq!(room.option(ENDING_EPOCH), 6, "the end rose with the start");
        assert!(room.set_option(ENDING_EPOCH, 3, true, &mut sink));
        assert_eq!(room.option(STARTING_EPOCH), 3, "the start fell with the end");
        assert!(room.set_option(STARTING_EPOCH, RANDOM_EPOCH, false, &mut sink));
        assert!(room.set_option(ENDING_EPOCH, 2, false, &mut sink));
        assert_eq!(room.option(STARTING_EPOCH), RANDOM_EPOCH, "a random start stays");
        let pulls: Vec<_> = sink.sent.iter().map(|(_, body)| (body[1], body[2])).collect();
        assert_eq!(pulls, [(4, 6), (5, 6), (5, 3), (4, 3)], "each change broadcast in order");
    }

    /// The rooms NeoEE hosted on 2026-12-23, seat by seat, give the colours its start messages
    /// had: 0, 1, 2 and 3 in the order people sat down, whichever rows those were; the lowest
    /// free one after somebody chose 15; and the same for a guest who came last, whose reply
    /// says nothing of rows 9 and 10. A second word of a seat changes nothing, a row left and
    /// taken again starts afresh, and a saved game's rows keep their colours.
    #[test]
    fn newcomers_take_the_lowest_free_colour() {
        let mut open = Room::new(true, 20);
        open.seat_host(1);
        let mut reply = [0u8; 128];
        let length = open.write_state(false, &mut reply).unwrap();
        let reply = &reply[..crate::index(length)];
        let colours = |room: &Room, rows: [u8; 4]| {
            rows.map(|row| room.slot(row).unwrap().options[usize::from(COLOUR)])
        };
        let mut ninth = Room::new(false, 20);
        ninth.accept_reply(reply, &[(1, 0), (2, 8)], 8).unwrap();
        ninth.seat_newcomer(2, 8);
        ninth.seat_newcomer(3, 9);
        ninth.seat_newcomer(4, 1);
        assert_eq!(colours(&ninth, [0, 8, 9, 1]), [0, 1, 2, 3]);
        assert!(!ninth.colour_free(2) && ninth.colour_free(4), "the chooser's");
        // Who came last sees the same, though its reply names rows 9 and 10 in another order.
        let mut last = Room::new(false, 20);
        last.accept_reply(reply, &[(1, 0), (3, 9), (2, 8), (4, 1)], 1).unwrap();
        assert_eq!(colours(&last, [0, 8, 9, 1]), [0, 1, 2, 3]);
        let mut sink = Record::default();
        let mut chose = Room::new(false, 20);
        chose.accept_reply(reply, &[(1, 0), (2, 8)], 8).unwrap();
        chose.receive((1, 0), &[0x65, 8, COLOUR, 15], NOBODY, &mut sink).unwrap();
        chose.receive((1, 0), &[0x65, 8, TEAM, 2], NOBODY, &mut sink).unwrap();
        chose.seat_newcomer(3, 9);
        assert_eq!(colours(&chose, [0, 8, 9, 1])[..3], [0, 15, 1]);
        chose.seat_newcomer(2, 8);
        assert_eq!(chose.slot(8).unwrap().options[..3], [HUMAN, 2, 15], "told again");
        chose.left(2, 8, &[], false, &mut sink);
        chose.seat_newcomer(5, 8);
        assert_eq!(chose.slot(8).unwrap().options[..3], [HUMAN, 0, 2], "somebody else's");
        assert_eq!(chose.seat_newcomer(6, ROWS), None, "no such row");
        // A saved game's rows keep the file's colours.
        chose.store_option(GAME_TYPE, ROOM_SAVED_GAME);
        chose.slots[2].options[..3].copy_from_slice(&[ABSENT, 1, 7]);
        chose.seat_newcomer(6, 2);
        assert_eq!(chose.slot(2).unwrap().options[..3], [HUMAN, 1, 7]);
    }

    /// Colours: humans and absent players hold theirs, observers and computers none; a taken
    /// colour gives way to the lowest free one, and a pass makes them distinct in slot order.
    #[test]
    fn colours_stay_distinct() {
        let mut room = hosted();
        room.slots[0].options[2] = 2;
        room.slots[1].options[2] = 2;
        room.slots[2].options[2] = 0;
        room.slots[3].options[2] = 1;
        assert!(room.colour_free(1), "a computer holds no colour");
        assert!(!room.colour_free(2));
        assert!(!room.colour_free(16), "only sixteen colours");
        assert_eq!(room.free_colour(1, 2), 1, "the lowest colour nobody else holds");
        assert_eq!(room.free_colour(2, 0), 0, "its own colour when only it holds it");
        room.make_colours_distinct();
        let colours: Vec<_> = room.slots[..3].iter().map(|s| s.options[2]).collect();
        assert_eq!(colours, [1, 2, 0], "slot 0 gave way first, in slot order");
        room.slots[2].options[usize::from(OBSERVER)] = 1;
        assert!(room.colour_free(0), "an observer holds none");
    }

    /// The start check: one team for everyone who plays refuses, team 0 or two teams start,
    /// observers do not count, and nobody playing refuses.
    #[test]
    fn everyone_on_one_team_cannot_start() {
        let mut room = hosted();
        assert_eq!(room.start_problem(), None, "all on team 0");
        for slot in &mut room.slots[..4] {
            slot.options[1] = 2;
        }
        assert_eq!(room.start_problem(), Some(StartProblem::OneTeam));
        room.slots[2].options[1] = 3;
        assert_eq!(room.start_problem(), None);
        room.slots[2].options[usize::from(OBSERVER)] = 1;
        assert_eq!(room.start_problem(), Some(StartProblem::OneTeam), "an observer is out");
        assert_eq!(Room::new(true, 1).start_problem(), Some(StartProblem::OneTeam));
    }

    /// Admission: the version string, then the number, then a free slot; a saved game seats a
    /// joiner only in the absent slot that kept its name.
    #[test]
    fn joiners_are_admitted_by_version_and_slot() {
        let mut room = hosted();
        assert_eq!(room.admit(4, b"Four", (b"1.10", 0x113), VERSION), Err(JOIN_OTHER_VERSION));
        assert_eq!(room.admit(4, b"Four", (b"1.13", 0x110), VERSION), Err(JOIN_OTHER_NUMBER));
        for client in 4..8 {
            assert!(room.admit(client, b"N", VERSION, VERSION).is_ok());
        }
        assert_eq!(room.admit(9, b"N", VERSION, VERSION), Err(JOIN_FULL));
        let mut sink = Record::default();
        room.set_game_type(true, &mut sink);
        room.left(3, 2, b"Three", true, &mut sink);
        assert_eq!(room.slot(2).unwrap().options[0], ABSENT);
        assert_eq!(room.absent_name(2), b"Three");
        assert_eq!(room.admit(9, b"Nine", VERSION, VERSION), Err(JOIN_NOT_IN_SAVED_GAME));
        assert_eq!(room.admit(9, b"Three", VERSION, VERSION), Ok(2));
        assert!(sink.sent.iter().any(|(to, b)| *to == To::All && b[..] == [0x69, 2, 0]));
        room.set_game_type(false, &mut sink);
        assert_eq!(room.slot(2).unwrap().options[0], HUMAN, "a seated rejoiner stays");
    }

    /// A client asks for its team and a colour over the wire; the host grants the team to
    /// everyone, refuses a taken colour back to the asker with the current value, and the
    /// client applies what returns.
    #[test]
    fn requests_go_through_the_host() {
        let mut host = hosted();
        host.slots[0].options[2] = 5;
        let mut client = Room::new(false, 20);
        let mut reply = [0u8; 128];
        let length = host.write_state(false, &mut reply).unwrap();
        let members = [(1, 0), (2, 1), (3, 2)];
        assert!(!client.accept_reply(&reply[..crate::index(length)], &members, 1).unwrap());
        assert_eq!(client.slot(1).unwrap().options[2], 0, "the lowest colour nobody else holds");
        let mut asked = Record::default();
        assert!(client.change_player_option(1, TEAM, 2, &mut asked));
        assert!(!client.change_player_option(2, TEAM, 2, &mut asked), "not its slot");
        assert!(!client.change_player_option(1, COLOUR, 5, &mut asked), "colour 5 is held");
        assert_eq!(asked.sent, [(To::Host, std::vec![0x66, 1, 2])]);
        assert_eq!(asked.events, [Event::Slot(2), Event::Slot(1)]);
        let mut answers = Record::default();
        let ctx = NOBODY;
        host.receive((2, 1), &asked.sent[0].1, ctx, &mut answers).unwrap();
        host.receive((2, 1), &[0x66, COLOUR, 5], ctx, &mut answers).unwrap();
        host.receive((3, 1), &[0x66, TEAM, 4], ctx, &mut answers).unwrap();
        assert_eq!(answers.sent.len(), 2, "a stranger's request for slot 1 is ignored");
        assert_eq!(answers.sent[0], (To::All, std::vec![0x65, 1, 1, 2]));
        assert_eq!(answers.sent[1], (To::Client(2), std::vec![0x65, 1, 2, 1]));
        client.receive((1, 0), &answers.sent[0].1, ctx, &mut Record::default()).unwrap();
        assert_eq!(client.slot(1).unwrap().options[1], 2, "the team applied");
    }

    /// A NeoEE host's 0x65 for rows 9 and 10, as captured (`65 08 00 01`, then `65 08 00 00`),
    /// fills and empties the joiner's row 9; the whole state's eight slots leave it alone; and
    /// a host takes no row from a message.
    #[test]
    fn a_ten_row_hosts_messages_fill_row_nine() {
        let mut client = Room::new(false, 20);
        let mut sink = Record::default();
        client.receive((1, 0), &[0x65, 8, 0, 1], NOBODY, &mut sink).unwrap();
        assert_eq!(client.rows(), ROWS);
        assert!(client.told(8) && !client.told(9) && client.told(7), "row 9 alone");
        assert_eq!(client.slot(8).unwrap().options[0], COMPUTER);
        client.receive((1, 0), &[0x65, 8, TEAM, 2], NOBODY, &mut sink).unwrap();
        let mut state = [0u8; 128];
        state[0] = GAME_STATE;
        let length = hosted().write_state(true, &mut state[1..]).unwrap();
        let whole = &state[..=crate::index(length)];
        client.receive((1, 0), whole, NOBODY, &mut sink).unwrap();
        assert_eq!(client.slot(8).unwrap().options[..2], [COMPUTER, 2], "kept");
        client.receive((1, 0), &[0x65, 8, 0, 0], NOBODY, &mut sink).unwrap();
        assert_eq!(client.slot(8).unwrap().options[0], OPEN);
        client.receive((1, 0), &[0x65, 10, 0, 1], NOBODY, &mut sink).unwrap();
        assert!(client.slot(10).is_none(), "ten rows and no more");
        let mut host = hosted();
        host.receive((1, 0), &[0x65, 8, 0, 1], NOBODY, &mut sink).unwrap();
        assert_eq!(host.rows(), SLOTS);
    }

    /// A NeoEE host of ten seats a joiner in row 9 by its record: the reply's eight slots are
    /// read as ever, the room has ten rows, the joiner owns its row with a colour nobody else
    /// holds, and what it asks for goes to the host as any row's. A record past the ten rows
    /// seats nobody, and a room of eight never gets the two rows.
    #[test]
    fn a_joiner_is_seated_in_row_nine() {
        let host = hosted();
        let mut reply = [0u8; 128];
        let length = host.write_state(false, &mut reply).unwrap();
        let reply = &reply[..crate::index(length)];
        let mut client = Room::new(false, 20);
        client.accept_reply(reply, &[(1, 0), (2, 1), (3, 2), (4, 8)], 8).unwrap();
        assert_eq!((client.rows(), client.own()), (ROWS, Some(8)));
        assert_eq!(client.slot(8).unwrap().client, 4);
        let colour = client.slot(8).unwrap().options[usize::from(COLOUR)];
        assert!(!client.taken_colours(8)[usize::from(colour)], "its own alone");
        assert_eq!(client.slot(9).unwrap().options[0], OPEN);
        assert!(client.told(8) && !client.told(9), "a person is known, the other row not");
        let mut asked = Record::default();
        assert!(client.change_player_option(8, TEAM, 2, &mut asked));
        assert_eq!(asked.sent, [(To::Host, std::vec![0x66, 1, 2])]);
        for (own, rows) in [(1, SLOTS), (10, SLOTS), (9, ROWS)] {
            let mut client = Room::new(false, 20);
            client.accept_reply(reply, &[(1, 0), (2, 1), (3, 2)], own).unwrap();
            assert_eq!(client.rows(), rows);
            assert_eq!(client.own().is_some(), own < rows);
        }
    }

    /// The host's own changes: a state change is its alone and never slot 0's, removes a seated
    /// client, and reaches the host itself as 0x65; clearing an observer takes a free colour.
    #[test]
    fn the_host_changes_slots_for_everyone() {
        let mut host = hosted();
        let mut sink = Record::default();
        assert!(!host.change_player_option(0, STATE, CLOSED, &mut sink), "slot 0 is the host's");
        assert!(host.change_player_option(2, STATE, CLOSED, &mut sink));
        assert!(!host.change_player_option(1, TEAM, 3, &mut sink), "a person's own team");
        assert!(host.change_player_option(3, CITIZENS, 2, &mut sink));
        assert_eq!(sink.events, [Event::Slot(0), Event::Kick(3), Event::Slot(1)]);
        let bodies: Vec<_> = sink.sent.iter().map(|(_, b)| b.clone()).collect();
        assert_eq!(bodies, [std::vec![0x65, 2, 0, 2], std::vec![0x65, 3, 3, 2]]);
        let mut applied = Record::default();
        for body in &bodies {
            host.receive((1, 0), body, NOBODY, &mut applied).unwrap();
        }
        assert_eq!(host.slot(2).unwrap().options[0], CLOSED);
        assert_eq!((host.capacity, host.computers, host.humans), (6, 1, 2), "recounted");
        assert!(applied.events.contains(&Event::SummaryChanged), "capacity changed");
        host.slots[1].options[4] = 1;
        host.slots[1].options[2] = 0;
        host.receive((1, 0), &[0x65, 1, OBSERVER, 0], NOBODY, &mut applied).unwrap();
        assert_eq!(host.slot(1).unwrap().options[2], 1, "colour 0 is the host's");
    }

    /// A game state carries the clients' ids and the game file; ids not in the room open their
    /// slots, and a file game makes the colours distinct.
    #[test]
    fn game_states_round_trip() {
        let mut host = hosted();
        host.file = Some(GameFile::new(&[b'a', 0, b'.', 0], 900, 0xdead, 0x22b9).unwrap());
        host.store_option(GAME_TYPE, ROOM_SAVED_GAME);
        host.slots[1].options[2] = 0;
        let mut sink = Record::default();
        host.send_game_state(&mut sink);
        let body = &sink.sent[0].1;
        assert_eq!(body.len(), 1 + 17 + 48 + 3 * 2 + 16, "type, options, slots, ids, file");
        let mut client = Room::new(false, 20);
        let ctx = Context { seated: &|id| id != 3, dialog: false };
        let mut seen = Record::default();
        client.receive((1, 0), body, ctx, &mut seen).unwrap();
        assert_eq!(client.slot(1).unwrap().client, 2);
        assert_eq!(client.slot(2).unwrap().options[0], OPEN, "client 3 is not in the room");
        let colours = (client.slot(0).unwrap().options[2], client.slot(1).unwrap().options[2]);
        assert_eq!(colours, (1, 0), "made distinct: slot 0 gives way first");
        assert_eq!(client.file().unwrap().size, 900);
        assert_eq!(seen.events, [Event::FileNamed, Event::StateArrived]);
        assert_eq!(client.receive((1, 0), &body[..40], ctx, &mut seen), Err(Error::Truncated));
        assert_eq!(client.receive((1, 0), &[0x70], ctx, &mut seen), Err(Error::Kind));
    }

    /// The connecting phase: the host's row connected, each other human waiting until the host
    /// relays its 0x68 as 0x69; a refusal fails a row; a cancel reaches clients.
    #[test]
    fn the_connecting_phase_waits_for_every_human() {
        let mut host = hosted();
        let (mut phase, done) = ConnectPhase::begin(&host);
        assert!(!done);
        assert_eq!(phase.row(3), None, "a computer has no row");
        let mut client = Room::new(false, 20);
        client.own = 1;
        let mut asked = Record::default();
        client.send_connect_status(true, &mut asked);
        assert_eq!(asked.sent, [(To::Host, std::vec![0x68, 1, 1])]);
        let mut relayed = Record::default();
        let ctx = Context { seated: &|_| true, dialog: true };
        host.receive((2, 1), &asked.sent[0].1, ctx, &mut relayed).unwrap();
        host.receive((3, 1), &[0x68, 1, 0], ctx, &mut relayed).unwrap();
        assert_eq!(relayed.sent, [(To::All, std::vec![0x69, 1, 1])], "only the slot's client");
        let mut shown = Record::default();
        client.receive((1, 0), &relayed.sent[0].1, ctx, &mut shown).unwrap();
        assert_eq!(shown.events, [Event::Connected { slot: 1, connected: true }]);
        assert!(!phase.set(1, true));
        assert!(phase.set(2, true), "every human connected");
        assert!(!phase.set(2, false));
        assert_eq!(phase.row(2), Some(Connection::Failed));
        host.send_cancel_connect(&mut relayed);
        client.receive((1, 0), &[0x6a], ctx, &mut shown).unwrap();
        assert_eq!(shown.events.last(), Some(&Event::ConnectCancelled));
    }

    /// The hand-over: the room's options become the 0xa9 fields (types 1 and 2 swapped, the
    /// variant one up, cheats off) and its slots the sixteen 0x5b blocks.
    #[test]
    fn the_room_becomes_the_games_options_and_blocks() {
        let mut host = hosted();
        let mut sink = Record::default();
        for (option, value) in [(1, 3), (3, 2), (4, 5), (6, 1), (7, 2), (8, 2), (9, 300)] {
            assert!(host.set_option(option, value, false, &mut sink));
        }
        host.set_option(CUSTOM_CIVILIZATIONS, 1, false, &mut sink);
        host.slots[2].options[usize::from(OBSERVER)] = 1;
        host.slots[3].options[1..4].copy_from_slice(&[2, 7, 3]);
        let base = GameOptions {
            custom_civilizations: 0,
            unapplied: 0,
            cheats: 1,
            difficulty: 1,
            ending_epoch: 14,
            speed: 1,
            game_type: 1,
            variant: 0,
            lock_speed: 0,
            lock_teams: 0,
            map_size: 0,
            record: 1,
            resources: 0,
            reveal: 0,
            starting_epoch: 0,
            unit_limit: 0,
            victory: 0,
            wonders: 0,
            map: b"",
        };
        let game = host.game_options(base, b"Continents");
        assert_eq!((game.game_type, game.map_size, game.resources), (0, 3, 2));
        assert_eq!((game.starting_epoch, game.ending_epoch, game.variant), (5, 5, 2));
        assert_eq!((game.difficulty, game.speed, game.unit_limit), (2, 2, 300));
        assert_eq!((game.cheats, game.record, game.custom_civilizations), (0, 1, 1));
        let mut out = [0u8; 128];
        let route = crate::original_engine::Route { for_slot: 1, from_slot: 0xfe };
        let length =
            original_lobby::encode(route, &original_lobby::Lobby::GameOptions(game), &mut out);
        assert_eq!(length, Ok(59 + 10), "the original's size");
        let kinds: Vec<_> = (0..16).map(|i| host.player_block(i, b"P").kind).collect();
        assert_eq!(kinds[..5], [1, 1, 2, 0, 4], "humans, an observer, a computer, open");
        assert!(kinds[8..].iter().all(|k| *k == original_lobby::BLOCK_CLOSED));
        let computer = host.player_block(3, b"ignored");
        assert_eq!((computer.colour, computer.team, computer.citizens), (0, 2, 3));
        assert_eq!(computer.name, b"", "only humans are named");
        let own = host.player_block(0, b"Host");
        assert_eq!((own.ready, own.last, own.name), (1, 0, &b"Host"[..]), "the local flag");
        assert_eq!(host.player_block(5, b"").last, 1, "a closed block keeps its default");
        host.store_option(GAME_TYPE, ROOM_SCENARIO);
        assert_eq!(host.game_options(base, b"x.scn").game_type, original_lobby::GAME_SCENARIO);
        assert_eq!(host.player_block(3, b"").saved_kind, 0, "a file game keeps the kinds");
    }

    mod fuzz_inputs;
}
