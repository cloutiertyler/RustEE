//! The original's lobby and start messages (`notes/network_messages.md` 3.5 and 6): the game
//! options (0xa9), a player's lobby block (0x5b), a player's network slot (0x6a), and the
//! loading handshake (0x5d, 0x5e, 0x94, 0x97, 0x98). These are game messages: the engine's
//! four-byte header, then the game's unused byte (written 0), then the fields, little-endian
//! and packed. Strings are the engine's (`u32` length plus two, the text, two zeros).
//!
//! The host sends 0xa9, 0x5b, 0x6a, 0x5d and 0x97 inside pre-game communications ticks (PT
//! count 0xff); the client answers 0x5e, 0x94 and 0x98 as datagrams of their own.

use crate::original_engine::{Error, Reader, Route, Writer};

pub const START_LOADING: u8 = 0x5d;
pub const START_LOADING_RESPONSE: u8 = 0x5e;
pub const PLAYER_INFORMATION: u8 = 0x5b;
pub const PLAYER_SLOT: u8 = 0x6a;
pub const LOAD_PERCENT: u8 = 0x94;
pub const LOAD_MAIN_SCREEN: u8 = 0x97;
pub const LOAD_MAIN_SCREEN_RESPONSE: u8 = 0x98;
pub const GAME_OPTIONS: u8 = 0xa9;
/// How far each row of the loading screen is, as the 0x94s say (`EEMLoadPercent::Execute`
/// 004b8cef: held to 100, then message 0x443 sets the row's bar).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Percents([u8; BLOCKS as usize]);

impl Percents {
    /// A 0x94's two words; a row past the sixteenth has no bar.
    pub fn note(&mut self, row: u32, percent: u32) {
        let held = u8::try_from(percent.min(100)).expect("at most 100");
        if let Some(bar) = usize::try_from(row).ok().and_then(|at| self.0.get_mut(at)) {
            *bar = held;
        }
        assert!(held <= 100, "a percent");
        assert!(row >= u32::from(BLOCKS) || self.row(row) == held, "kept");
    }

    /// Row `row`'s percent.
    pub fn row(&self, row: u32) -> u8 {
        let percent = usize::try_from(row).ok().and_then(|at| self.0.get(at)).copied();
        assert!(percent.is_some() || row >= u32::from(BLOCKS), "a row a block");
        assert!(percent.is_none_or(|p| p <= 100), "held to 100");
        percent.unwrap_or(0)
    }
}

/// Lobby blocks, one per possible player (`DAT_0091881c`, 0x38 bytes each).
pub const BLOCKS: u8 = 16;
/// A block's type (`+0`): a computer player, a human, an open slot, a closed one.
pub const BLOCK_COMPUTER: u32 = 0;
pub const BLOCK_HUMAN: u32 = 1;
/// A person who watches.
pub const BLOCK_OBSERVER: u32 = 2;
pub const BLOCK_OPEN: u32 = 3;
pub const BLOCK_CLOSED: u32 = 4;
/// The game types of the options (`+0x3d8`).
pub const GAME_RANDOM_MAP: u32 = 0;
pub const GAME_SCENARIO: u32 = 1;
pub const GAME_SAVED: u32 = 2;
/// The network slot that is nobody's.
pub const NO_SLOT: u8 = 0xff;

/// The whole game options (0xa9, `EEMFullGameOptions`, export 004b64ee): wire order, with the
/// lobby options' offsets (`DAT_0091881c + 0x3d4..`) in each field's comment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameOptions<'a> {
    /// `+0x406`: civilization point limits enforced, the room's "use custom civilizations" box
    /// (`original_room` option 12; `EECivilization::CanAfford` 005219f8 ignores the limit when
    /// clear). Earlier read as team islands.
    pub custom_civilizations: u8,
    /// `+0x407`: sent, never applied by `Execute` 004b642f.
    pub unapplied: u8,
    /// `+0x404`: cheat codes allowed.
    pub cheats: u8,
    /// `+0x3f8`: computer difficulty, 0 to 2.
    pub difficulty: u32,
    /// `+0x3e4`: the ending epoch.
    pub ending_epoch: u32,
    /// `+0x3d4`: the game speed setting, 0 to 3 (`dbworld` speeds 1.0, 1.5, 2.0, 2.5).
    pub speed: u32,
    /// `+0x3d8`: [`GAME_RANDOM_MAP`], [`GAME_SCENARIO`] or [`GAME_SAVED`].
    pub game_type: u32,
    /// `+0x3e8`: the variant (`dbgamevariant`).
    pub variant: u32,
    /// `+0x402`, `+0x401`: speed and teams locked.
    pub lock_speed: u8,
    pub lock_teams: u8,
    /// `+0x3dc`: the map size, 0 to 5.
    pub map_size: u32,
    /// `+0x405`: record the game.
    pub record: u8,
    /// `+0x3ec`: the starting resources preset.
    pub resources: u32,
    /// `+0x403`: reveal the map.
    pub reveal: u8,
    /// `+0x3e0`: the starting epoch (14 random).
    pub starting_epoch: u32,
    /// `+0x3f0`: the unit limit.
    pub unit_limit: u32,
    /// `+0x400`: victory allowed.
    pub victory: u8,
    /// `+0x3f4`: wonders for victory.
    pub wonders: u32,
    /// `+0x3a8`: the random map's generator, or the scenario's or saved game's file name.
    pub map: &'a [u8],
}

/// A lobby block (0x5b, `EEMFullPlayerInformation`, export 004bac63), wire order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerInformation<'a> {
    /// `+0x20`: which block, 0 to 15.
    pub index: u32,
    /// `+0`: [`BLOCK_COMPUTER`], [`BLOCK_HUMAN`] (or 2), [`BLOCK_OPEN`], else closed.
    pub kind: u32,
    /// `+4`: the kind this block had in the file the game plays: the room's hand-over copies
    /// each kind there for a scenario or saved game (0067d57f), and outside a WON lobby a
    /// joiner taking an open block of a saved game (`DAT_00918bf4` 2) whose `+4` is a person (1)
    /// or an observer (2) is seated with that kind rather than its request's (004c26ff).
    pub saved_kind: u32,
    pub name: &'a [u8],
    /// `+0x1c`: **[gap]**, 0 on a join.
    pub unread: u32,
    pub colour: u32,
    /// 0 for none.
    pub team: u32,
    /// The starting citizens bonus.
    pub citizens: u32,
    pub ready: u8,
    /// Whether the block is the receiver's own; the client recomputes it.
    pub local: u8,
    /// `+0x36`: **[gap]**, 1 by default.
    pub last: u8,
}

/// The lobby and start messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lobby<'a> {
    /// 0xa9.
    GameOptions(GameOptions<'a>),
    /// 0x5b.
    PlayerInformation(PlayerInformation<'a>),
    /// 0x6a: block `index` plays from network `slot` (0xfe the host), with a flag and its
    /// address as text. The flag is the connection's behind-firewall byte: the host's map at
    /// `EEServer+0x220` keeps, per slot, the 0x22's `+0x38` (004c3b26), the request's `bool`
    /// (`EEWonNet+0x186 == 1`, `EEAJoinOrHostAGame::Execute` 00402bb8), and the 0x6a takes the
    /// node's value (`+0xd`, 004c49f2) into `EEMPlayerSlotInfo_004c523d`.
    PlayerSlot { index: u8, slot: u8, flag: u8, address: &'a [u8] },
    /// 0x5d: the human players and the synchronized generator's seed.
    StartLoading { players: u8, seed: u32 },
    /// 0x5e: loaded. The sender's network slot, its game player slot, and a byte left 0.
    StartLoadingResponse { slot: u8, player: u8, unread: u8 },
    /// 0x94: loading progress, two words, the second the percent.
    LoadPercent { first: u32, percent: u32 },
    /// 0x97: 0 enters the game screen.
    LoadMainScreen { mode: u8 },
    /// 0x98: on the game screen: the sender's network slot and its block.
    LoadMainScreenResponse { slot: u8, index: u8 },
}

/// The world player each person's block plays in a scenario (`CreateGame` 0052599b, the walk at
/// 00525fe1..00526016, which a saved game never reaches: [`saved_players`]; `notes/parity.md`
/// 7.8): the file makes the
/// players, and the blocks of kind 1 or 2 are walked in order, each taking the next of the
/// file's blocks from the one after the previous person's, skipping those the file marks free
/// (`+0x36`; the first person stops at the file's block 0 whatever it holds), and playing its
/// world player (the file's block plus one). `kinds` are the lobby's blocks', `free` the file's
/// own. A walk past the sixteenth block finds no player, where the original would crash.
pub fn file_players(kinds: &[u32; 16], free: &[bool; 16]) -> [Option<u8>; 16] {
    let mut players = [None; 16];
    // The file's block the next person's search starts from (the previous one's plus one).
    let mut start = 0u8;
    for (block, kind) in (0u8..).zip(kinds) {
        if *kind != BLOCK_HUMAN && *kind != BLOCK_OBSERVER {
            continue;
        }
        let mut at = start;
        while at != 0 && at < BLOCKS && free[usize::from(at)] {
            at += 1;
        }
        if at >= BLOCKS {
            break;
        }
        players[usize::from(block)] = Some(at + 1);
        start = at + 1;
    }
    assert!(players.iter().flatten().all(|p| (1..=BLOCKS).contains(p)), "world players 1..16");
    assert!(
        players.iter().flatten().zip(players.iter().flatten().skip(1)).all(|(a, b)| a < b),
        "people take rising players"
    );
    players
}

/// The world player each person's block plays in a saved game: the first of the file's players
/// with the person's name, letter for letter. `CreateGame` 0052599b leaves a saved game's
/// players as the file has them, and every machine then finds its own person among them by name
/// (`SetUpGame` 0052e7c8), as the host does everyone for the seats it announces
/// (`SendPlayerSlotInfos` 004c483a, which takes other cases too); so the order of the room's
/// blocks says nothing. `people` holds the lobby's blocks' names, none where nobody sits, and
/// `names` the file's players', nature's first. A name the file does not have plays nobody (the
/// original's room refuses it), and so does the second person of one name, where the original
/// would give both the same player **[port]**.
pub fn saved_players(people: &[Option<&[u8]>; 16], names: &[&[u8]]) -> [Option<u8>; 16] {
    assert!(names.len() <= usize::from(BLOCKS) + 1, "nature and sixteen players");
    let mut players = [None; 16];
    let mut taken = 0u32;
    for (player, person) in players.iter_mut().zip(people) {
        let Some(person) = person else { continue };
        let found = names.iter().skip(1).position(|name| name == person);
        let Some(found) = found.and_then(|at| u8::try_from(at + 1).ok()) else { continue };
        if taken >> found & 1 == 0 {
            *player = Some(found);
            taken |= 1 << found;
        }
    }
    assert_eq!(taken & 1, 0, "nobody plays nature");
    assert_eq!(taken.count_ones() as usize, players.iter().flatten().count(), "one each");
    players
}

/// The most people a scenario with the blocks `free` (`+0x36`) has players for, by the walk of
/// [`file_players`]: the first block whatever it holds, and every other the file does not mark
/// free. The original's room compares nothing with it, and its `CreateGame` takes a null player
/// for the person past it (00526016), so a host must refuse such a start **[port]**.
pub fn file_places(free: &[bool; 16]) -> u8 {
    let others = free[1..].iter().filter(|free| !**free).count();
    let places = 1 + u8::try_from(others).expect("fifteen at most");
    assert!((1..=BLOCKS).contains(&places), "a place at least");
    assert!(free[1..].iter().any(|f| *f) || places == BLOCKS, "every block a place");
    places
}

/// The type byte of a message.
pub fn kind(message: &Lobby<'_>) -> u8 {
    let kind = match message {
        Lobby::GameOptions(_) => GAME_OPTIONS,
        Lobby::PlayerInformation(_) => PLAYER_INFORMATION,
        Lobby::PlayerSlot { .. } => PLAYER_SLOT,
        Lobby::StartLoading { .. } => START_LOADING,
        Lobby::StartLoadingResponse { .. } => START_LOADING_RESPONSE,
        Lobby::LoadPercent { .. } => LOAD_PERCENT,
        Lobby::LoadMainScreen { .. } => LOAD_MAIN_SCREEN,
        Lobby::LoadMainScreenResponse { .. } => LOAD_MAIN_SCREEN_RESPONSE,
    };
    assert!((0x41..=0xaa).contains(&kind), "a game message type");
    assert_ne!(kind, 0x60, "single options are not part of the sequence");
    kind
}

/// Writes `message` with its header into `out` (byte 0 left zero for the cipher key), returning
/// its length.
pub fn encode(route: Route, message: &Lobby<'_>, out: &mut [u8]) -> Result<u32, Error> {
    let mut w = Writer { bytes: out, at: 0 };
    w.put(&[0, kind(message), route.for_slot, route.from_slot, 0])?;
    match *message {
        Lobby::GameOptions(options) => encode_options(&mut w, &options)?,
        Lobby::PlayerInformation(block) => encode_block(&mut w, &block)?,
        Lobby::PlayerSlot { index, slot, flag, address } => {
            w.put(&[index, slot, flag])?;
            w.text(address)?;
        }
        Lobby::StartLoading { players, seed } => {
            w.put(&[players])?;
            w.put(&seed.to_le_bytes())?;
        }
        Lobby::StartLoadingResponse { slot, player, unread } => w.put(&[slot, player, unread])?,
        Lobby::LoadPercent { first, percent } => {
            w.put(&first.to_le_bytes())?;
            w.put(&percent.to_le_bytes())?;
        }
        Lobby::LoadMainScreen { mode } => w.put(&[mode])?,
        Lobby::LoadMainScreenResponse { slot, index } => w.put(&[slot, index])?,
    }
    let written = w.at;
    assert!(written > crate::original_game::HEADER_BYTES, "a header and fields");
    assert_eq!(w.bytes[1], kind(message), "the type in byte 1");
    assert_eq!(crate::original_game::size(&w.bytes[..crate::index(written)]), Ok(written));
    Ok(written)
}

fn encode_options(w: &mut Writer<'_>, o: &GameOptions<'_>) -> Result<(), Error> {
    let before = w.at;
    w.put(&[o.custom_civilizations, o.unapplied, o.cheats])?;
    for word in [o.difficulty, o.ending_epoch, o.speed, o.game_type, o.variant] {
        w.put(&word.to_le_bytes())?;
    }
    w.put(&[o.lock_speed, o.lock_teams])?;
    w.put(&o.map_size.to_le_bytes())?;
    w.put(&[o.record])?;
    w.put(&o.resources.to_le_bytes())?;
    w.put(&[o.reveal])?;
    w.put(&o.starting_epoch.to_le_bytes())?;
    w.put(&o.unit_limit.to_le_bytes())?;
    w.put(&[o.victory])?;
    w.put(&o.wonders.to_le_bytes())?;
    assert_eq!(w.at - before, 48, "the fixed fields end at byte 53");
    w.text(o.map)?;
    assert_eq!(w.at - before, 54 + u32::try_from(o.map.len()).expect("short"), "and the map");
    Ok(())
}

fn encode_block(w: &mut Writer<'_>, b: &PlayerInformation<'_>) -> Result<(), Error> {
    let before = w.at;
    for word in [b.index, b.kind, b.saved_kind] {
        w.put(&word.to_le_bytes())?;
    }
    w.text(b.name)?;
    for word in [b.unread, b.colour, b.team, b.citizens] {
        w.put(&word.to_le_bytes())?;
    }
    w.put(&[b.ready, b.local, b.last])?;
    let name = u32::try_from(b.name.len()).expect("short");
    assert_eq!(w.at - before, 37 + name, "three words, the name, four words, three bytes");
    assert!(w.at >= before + 37, "the name's count and zeros are in");
    Ok(())
}

/// Reads a lobby or start message. Every field must be present; what follows is left unread
/// ([`crate::original_engine::decode`]).
pub fn decode(bytes: &[u8]) -> Result<(Route, Lobby<'_>), Error> {
    let mut r = Reader { bytes, at: 0 };
    let header = r.take(crate::original_game::HEADER_BYTES)?;
    let (kind, route) = (header[1], Route { for_slot: header[2], from_slot: header[3] });
    let message = match kind {
        GAME_OPTIONS => Lobby::GameOptions(decode_options(&mut r)?),
        PLAYER_INFORMATION => Lobby::PlayerInformation(decode_block(&mut r)?),
        PLAYER_SLOT => {
            Lobby::PlayerSlot { index: r.u8()?, slot: r.u8()?, flag: r.u8()?, address: r.text()? }
        }
        START_LOADING => Lobby::StartLoading { players: r.u8()?, seed: r.u32()? },
        START_LOADING_RESPONSE => {
            Lobby::StartLoadingResponse { slot: r.u8()?, player: r.u8()?, unread: r.u8()? }
        }
        LOAD_PERCENT => Lobby::LoadPercent { first: r.u32()?, percent: r.u32()? },
        LOAD_MAIN_SCREEN => Lobby::LoadMainScreen { mode: r.u8()? },
        LOAD_MAIN_SCREEN_RESPONSE => {
            Lobby::LoadMainScreenResponse { slot: r.u8()?, index: r.u8()? }
        }
        _ => return Err(Error::Kind),
    };
    assert!(crate::index(r.at) <= bytes.len(), "within the message");
    assert_eq!(self::kind(&message), kind, "decoded as its type");
    assert!(r.at > crate::original_game::HEADER_BYTES, "past the header");
    Ok((route, message))
}

fn decode_options<'a>(r: &mut Reader<'a>) -> Result<GameOptions<'a>, Error> {
    let before = r.at;
    let options = GameOptions {
        custom_civilizations: r.u8()?,
        unapplied: r.u8()?,
        cheats: r.u8()?,
        difficulty: r.u32()?,
        ending_epoch: r.u32()?,
        speed: r.u32()?,
        game_type: r.u32()?,
        variant: r.u32()?,
        lock_speed: r.u8()?,
        lock_teams: r.u8()?,
        map_size: r.u32()?,
        record: r.u8()?,
        resources: r.u32()?,
        reveal: r.u8()?,
        starting_epoch: r.u32()?,
        unit_limit: r.u32()?,
        victory: r.u8()?,
        wonders: r.u32()?,
        map: r.text()?,
    };
    assert!(r.at - before >= 54, "the fixed fields and a string");
    // The map may come without its two closing zeros, which the reader does not insist on.
    assert!(options.map.len() + 52 <= crate::index(r.at - before), "the map inside");
    Ok(options)
}

fn decode_block<'a>(r: &mut Reader<'a>) -> Result<PlayerInformation<'a>, Error> {
    let before = r.at;
    let block = PlayerInformation {
        index: r.u32()?,
        kind: r.u32()?,
        saved_kind: r.u32()?,
        name: r.text()?,
        unread: r.u32()?,
        colour: r.u32()?,
        team: r.u32()?,
        citizens: r.u32()?,
        ready: r.u8()?,
        local: r.u8()?,
        last: r.u8()?,
    };
    assert!(r.at - before >= 37, "the fixed fields and a string");
    // The name may come without its two closing zeros, which the reader does not insist on.
    assert!(block.name.len() + 35 <= crate::index(r.at - before), "the name inside");
    Ok(block)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    const HOST: Route = Route { for_slot: 1, from_slot: 0xfe };

    const OPTIONS: GameOptions<'static> = GameOptions {
        custom_civilizations: 0,
        unapplied: 0,
        cheats: 0,
        difficulty: 1,
        ending_epoch: 14,
        speed: 0,
        game_type: GAME_SCENARIO,
        variant: 0,
        lock_speed: 1,
        lock_teams: 0,
        map_size: 0,
        record: 0,
        resources: 0,
        reveal: 0,
        starting_epoch: 0,
        unit_limit: 200,
        victory: 1,
        wonders: 0,
        map: b"probe.scn",
    };

    /// Every message encodes and decodes back to itself, with its header, the game's zero byte
    /// and the size the tick splitter computes.
    #[test]
    fn lobby_messages_round_trip() {
        let block = PlayerInformation {
            index: 1,
            kind: BLOCK_HUMAN,
            saved_kind: BLOCK_HUMAN,
            name: b"Probe",
            unread: 0,
            colour: 2,
            team: 0,
            citizens: 0,
            ready: 0,
            local: 0,
            last: 1,
        };
        let messages = [
            Lobby::GameOptions(OPTIONS),
            Lobby::PlayerInformation(block),
            Lobby::PlayerSlot { index: 1, slot: 1, flag: 0, address: b"10.0.0.2" },
            Lobby::StartLoading { players: 2, seed: 0x1234 },
            Lobby::StartLoadingResponse { slot: 1, player: 2, unread: 0 },
            Lobby::LoadPercent { first: 0, percent: 40 },
            Lobby::LoadMainScreen { mode: 0 },
            Lobby::LoadMainScreenResponse { slot: 1, index: 1 },
        ];
        let mut out = [0u8; 128];
        for message in &messages {
            let length = encode(HOST, message, &mut out).unwrap();
            let bytes = &out[..length as usize];
            assert_eq!(bytes[..5], [0, kind(message), 1, 0xfe, 0], "{message:?}");
            assert_eq!(decode(bytes), Ok((HOST, *message)), "{message:?}");
        }
    }

    /// The sizes are the original's: 0xa9 is 53 bytes and its string, 0x5b 42 and its name,
    /// 0x6a 14 and its address, 0x5d 10, 0x5e 8, 0x97 6, 0x98 7.
    #[test]
    fn sizes_are_the_originals() {
        let mut out = [0u8; 128];
        let options = Lobby::GameOptions(GameOptions { map: b"", ..OPTIONS });
        assert_eq!(encode(HOST, &options, &mut out), Ok(59));
        let slot = Lobby::PlayerSlot { index: 0, slot: 0xfe, flag: 0, address: b"abcd" };
        assert_eq!(encode(HOST, &slot, &mut out), Ok(18));
        let sized = [
            (Lobby::StartLoading { players: 2, seed: 1 }, 10),
            (Lobby::StartLoadingResponse { slot: 1, player: 1, unread: 0 }, 8),
            (Lobby::LoadMainScreen { mode: 0 }, 6),
            (Lobby::LoadMainScreenResponse { slot: 1, index: 1 }, 7),
            (Lobby::LoadPercent { first: 0, percent: 0 }, 13),
        ];
        for (message, size) in sized {
            assert_eq!(encode(HOST, &message, &mut out), Ok(size), "{message:?}");
        }
        let screen = Lobby::LoadMainScreen { mode: 0 };
        assert_eq!(encode(HOST, &screen, &mut out), Ok(6));
        assert_eq!(decode(&out[..7]), Ok((HOST, screen)), "a byte after the fields");
        assert_eq!(decode(&[0, 0x4c, 0, 0, 0, 1, 2, 3, 4, 0]), Err(Error::Kind), "an order");
        assert_eq!(decode(&out[..4]), Err(Error::Truncated));
    }

    /// The people of a file game walk the file's blocks as `CreateGame` does: the first takes
    /// player 1 whatever the file's block 0 is, each next one the next block not marked free
    /// after the previous person's, computers in the lobby's blocks taking nothing; so a person
    /// lands on a file's computer when that comes first, and a walk past the sixteenth block
    /// finds no player.
    #[test]
    fn people_walk_the_files_blocks() {
        let mut kinds = [BLOCK_CLOSED; 16];
        (kinds[0], kinds[1], kinds[2], kinds[5]) =
            (BLOCK_HUMAN, BLOCK_COMPUTER, BLOCK_OBSERVER, BLOCK_HUMAN);
        let mut free = [true; 16];
        (free[1], free[3], free[4]) = (false, false, false);
        let players = file_players(&kinds, &free);
        assert_eq!(players[0], Some(1), "block 0 is taken however the file marks it");
        assert_eq!((players[1], players[2], players[5]), (None, Some(2), Some(4)));
        assert_eq!(players.iter().flatten().count(), 3, "only the people");
        let none = file_players(&[BLOCK_HUMAN; 16], &[true; 16]);
        assert_eq!((none[0], none[1]), (Some(1), None), "nothing past the last block");
        let full = file_players(&[BLOCK_HUMAN; 16], &[false; 16]);
        assert_eq!(full[15], Some(16), "sixteen people, sixteen players");
    }

    /// The people of a saved game have the file's player of their name wherever they sit, as in
    /// the game of 2026-12-23 whose NeoEE host, in block 0, played player 2: a computer between
    /// them, another case, a name the file lacks, nature's and a second person of one name.
    #[test]
    fn people_of_a_saved_game_go_by_name() {
        let file: [&[u8]; 5] = [b"World", b"Ann", b"Computer", b"Bob", b"Cy"];
        let mut people = [None; 16];
        (people[0], people[1], people[4]) = (Some(&b"Bob"[..]), Some(&b"Ann"[..]), None);
        assert_eq!(saved_players(&people, &file)[..5], [Some(3), Some(1), None, None, None]);
        people[2] = Some(b"Cy");
        assert_eq!(saved_players(&people, &file)[2], Some(4));
        for nobody in [&b"cy"[..], b"Dee", b"World", b"Bob"] {
            people[2] = Some(nobody);
            assert_eq!(saved_players(&people, &file)[..3], [Some(3), Some(1), None]);
        }
        assert_eq!(saved_players(&[None; 16], &file), [None; 16], "nobody");
    }

    /// A map's or a person's name that fills its count with no closing zeros, as a damaged or
    /// hostile message has it, is read whole: it once stopped the game at an assertion.
    #[test]
    fn a_name_without_its_closing_zeros_is_read() {
        let mut bytes = [0u8; 200];
        let options = GameOptions { map: b"ab", ..OPTIONS };
        let length = encode(HOST, &Lobby::GameOptions(options), &mut bytes).unwrap();
        let end = crate::index(length);
        assert_eq!(bytes[end - 4..end], [b'a', b'b', 0, 0], "the map is last");
        bytes[end - 2..end].copy_from_slice(b"cd");
        let Ok((_, Lobby::GameOptions(read))) = decode(&bytes[..end]) else { panic!("read") };
        assert_eq!(read.map, b"abcd");
        // Header, three words, the name's count, the name.
        let mut block = std::vec![0u8; 5 + 12 + 4 + 4 + 16 + 3];
        (block[1], block[17]) = (PLAYER_INFORMATION, 4);
        block[21..25].copy_from_slice(b"Anna");
        let Ok((_, Lobby::PlayerInformation(read))) = decode(&block) else { panic!("read") };
        assert_eq!(read.name, b"Anna");
    }
}
