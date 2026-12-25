//! Replays: the host's communications ticks, in order, with the checksums the clients agreed
//! on. The ticks alone reproduce the game; the checksums let playback check itself.
//!
//! Little-endian. A header: `EERP`, `u32` version (8), `u32` seed (the synchronized
//! generator's starting state), `u8` players, `u64` setup
//! (an identity the caller chooses for what the world started from, such as a hash of the
//! scenario). Then records, each a `u8` kind: 1, a turn: `u32` length and that many bytes of
//! [`wire`](super::wire) turn message; 2, an agreed checksum: `u32` turn and `u64` checksum; 3
//! (from version 4), the settings the game started from, as text for a person: `u32` length and
//! that many bytes, read by nothing that plays the replay. From version 7: 4, what the person
//! skipped with Escape before the next tick: a `u8` ([`Skipped`]); 5, a step of a game over the
//! original's protocol: `u32` length and that many bytes of [`replay_network`](super::replay_network),
//! each physics tick followed by the checksum it reached; 6, the command line words that start the
//! same game again, a line each: `u32` length and that many bytes.

use super::replay_network::{self, Step};
use super::wire;
use game::world::World;

pub const MAGIC: [u8; 4] = *b"EERP";
/// Version 2: the seed became the original's `u32` generator state. Version 3: peers run the
/// scenario's triggers inside each tick (`Scenario`), so a scenario with triggers plays and sums
/// differently; earlier replays are refused rather than failing at their first checksum. Version
/// 4: a settings record may follow the header; version 3 replays, which have none, still read.
/// Version 5: a move's members carry their settings as a `u16` (the facing byte,
/// `game::group_move::FACING_REQUIRED`) under a new wire tag; the old tag is read still, so
/// versions 3 and 4 play as before, and a reader older than 5 refuses a replay that may hold
/// the new tag rather than failing at its first move. Version 6: a cast on a unit carries the
/// target's tile under a new tag; an older replay plays up to its first such cast. Version 7: the
/// records 4 to 6, which a reader older than 7 refuses. Version 8: a network game's
/// checksums, votes and save requests ([`Step`] kinds 10 to 13).
pub const VERSION: u32 = 8;
/// The oldest version read: the records it has are laid out as the current ones.
pub const VERSION_MIN: u32 = 3;
/// The longest settings text a replay keeps.
pub const SETTINGS_BYTES_MAX: u32 = 4096;
pub const HEADER_BYTES: u32 = 4 + 4 + 4 + 1 + 8;
const _: () = assert!(HEADER_BYTES == 21, "magic, version, a one-word seed, players, setup");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub seed: u32,
    pub players: u8,
    pub setup: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Record<'a> {
    Turn(&'a [u8]),
    Agreed {
        turn: u32,
        checksum: u64,
    },
    /// What the game started from, for a person reading the replay: the scenario or saved game,
    /// the random map's settings, the player.
    Settings(&'a [u8]),
    /// The person skipped this before the next tick (version 7 on).
    Skipped(Skipped),
    /// A step of a game over the original's protocol, undecoded
    /// ([`replay_network::decode`](super::replay_network::decode)).
    Network(&'a [u8]),
    /// The command line words that start the same game again, a line each.
    Arguments(&'a [u8]),
}

/// What the person's Escape ends, which no command carries: the original ends a cinematic by
/// `EEMEndCinematic` (0x9d, `Execute` 004b5e3d) and a message by thread message 0x508
/// (`ShowNextDialogMessage_005a45ca`), and both change the scenario's triggers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skipped {
    Cinematic,
    Message,
}

impl Skipped {
    /// Its byte in a record.
    pub fn kind(self) -> u8 {
        let kind = match self {
            Skipped::Cinematic => 1,
            Skipped::Message => 2,
        };
        assert!(kind != 0, "no kind is zero");
        assert!(kind <= 2, "a known kind");
        kind
    }

    /// The one of byte `kind`.
    pub fn of(kind: u8) -> Option<Skipped> {
        let found = match kind {
            1 => Some(Skipped::Cinematic),
            2 => Some(Skipped::Message),
            _ => None,
        };
        assert!(found.is_some() == (1..=2).contains(&kind), "the two");
        assert!(found.is_none_or(|f| f.kind() == kind), "its own byte");
        found
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not a replay, or a version this reader does not know.
    NotAReplay,
    Truncated {
        offset: u32,
    },
    /// An unknown record kind, or a turn longer than any turn can be.
    Malformed {
        offset: u32,
    },
    /// A turn the client could not apply.
    Turn {
        offset: u32,
        error: super::ClientError,
    },
    /// The world's checksum after a turn is not the one recorded.
    Mismatch {
        turn: u32,
        recorded: u64,
        played: u64,
    },
    /// A game over the original's protocol, which the app plays back (`--replay`).
    OverTheNetwork {
        offset: u32,
    },
}

/// Writes the header into `out` (at least [`HEADER_BYTES`]).
pub fn encode_header(header: &Header, out: &mut [u8]) -> u32 {
    let bytes = &mut out[..HEADER_BYTES as usize];
    bytes[..4].copy_from_slice(&MAGIC);
    bytes[4..8].copy_from_slice(&VERSION.to_le_bytes());
    bytes[8..12].copy_from_slice(&header.seed.to_le_bytes());
    bytes[12] = header.players;
    bytes[13..21].copy_from_slice(&header.setup.to_le_bytes());
    assert_eq!(bytes.len(), 21);
    assert_eq!(bytes[..4], MAGIC);
    HEADER_BYTES
}

/// Writes a turn record holding `message` into `out`; `None` if it does not fit.
pub fn encode_turn(message: &[u8], out: &mut [u8]) -> Option<u32> {
    let length = u32::try_from(message.len()).ok()?;
    let total = 1 + 4 + message.len();
    let slot = out.get_mut(..total)?;
    slot[0] = 1;
    slot[1..5].copy_from_slice(&length.to_le_bytes());
    slot[5..].copy_from_slice(message);
    assert!(length <= wire::TURN_BYTES_MAX);
    assert_eq!(slot[0], 1);
    u32::try_from(total).ok()
}

/// Writes an agreed-checksum record into `out` (13 bytes).
pub fn encode_agreed(turn: u32, checksum: u64, out: &mut [u8]) -> u32 {
    let slot = &mut out[..13];
    slot[0] = 2;
    slot[1..5].copy_from_slice(&turn.to_le_bytes());
    slot[5..13].copy_from_slice(&checksum.to_le_bytes());
    assert_eq!(slot.len(), 13);
    assert_eq!(slot[0], 2);
    13
}

/// Writes a settings record holding `text` into `out`; `None` if it does not fit or is longer
/// than [`SETTINGS_BYTES_MAX`].
pub fn encode_settings(text: &[u8], out: &mut [u8]) -> Option<u32> {
    let length = u32::try_from(text.len()).ok().filter(|l| *l <= SETTINGS_BYTES_MAX)?;
    let slot = out.get_mut(..5 + text.len())?;
    slot[0] = 3;
    slot[1..5].copy_from_slice(&length.to_le_bytes());
    slot[5..].copy_from_slice(text);
    assert_eq!(slot.len(), 5 + text.len(), "the framing and the text");
    assert!(length <= SETTINGS_BYTES_MAX);
    Some(5 + length)
}

/// Writes what the person skipped into `out` (2 bytes).
pub fn encode_skipped(skipped: Skipped, out: &mut [u8]) -> u32 {
    let slot = &mut out[..2];
    slot.copy_from_slice(&[4, skipped.kind()]);
    assert_eq!(slot[0], 4);
    assert_eq!(Skipped::of(slot[1]), Some(skipped), "read back");
    2
}

/// Writes a network step's record into `out`; `None` if it does not fit.
pub fn encode_network(step: &Step<'_>, out: &mut [u8]) -> Option<u32> {
    let length = replay_network::encode(step, out.get_mut(5..)?)?;
    out[0] = 5;
    out[1..5].copy_from_slice(&length.to_le_bytes());
    assert!(length <= replay_network::STEP_BYTES_MAX);
    assert!(length > 0, "a step has a kind");
    Some(5 + length)
}

/// Writes the command line words `text`, a line each, into `out`; `None` if they do not fit or
/// are longer than [`SETTINGS_BYTES_MAX`].
pub fn encode_arguments(text: &[u8], out: &mut [u8]) -> Option<u32> {
    let written = encode_settings(text, out)?;
    out[0] = 6;
    assert!(written <= 5 + SETTINGS_BYTES_MAX);
    assert!(written >= 5, "the framing at least");
    Some(written)
}

/// A replay file's header and its records.
#[derive(Clone, Copy, Debug)]
pub struct Replay<'a> {
    pub header: Header,
    bytes: &'a [u8],
}

impl<'a> Replay<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Replay<'a>, Error> {
        let head = bytes.get(..HEADER_BYTES as usize).ok_or(Error::NotAReplay)?;
        let version = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
        if head[..4] != MAGIC || !(VERSION_MIN..=VERSION).contains(&version) {
            return Err(Error::NotAReplay);
        }
        let word = |at: usize| {
            let mut value = [0u8; 8];
            value.copy_from_slice(&head[at..at + 8]);
            u64::from_le_bytes(value)
        };
        let seed = u32::from_le_bytes([head[8], head[9], head[10], head[11]]);
        let header = Header { seed, players: head[12], setup: word(13) };
        assert_eq!(head.len(), HEADER_BYTES as usize);
        assert_eq!(head[..4], MAGIC);
        Ok(Replay { header, bytes })
    }

    /// The records in order; an error ends the iteration.
    pub fn records(&self) -> Records<'a> {
        assert!(self.bytes.len() >= HEADER_BYTES as usize);
        assert_eq!(self.bytes[..4], MAGIC, "parse checked it");
        Records { bytes: self.bytes, at: HEADER_BYTES as usize, failed: false }
    }

    /// Plays the replay into `world` (built from the recorded setup and seed), checking every
    /// recorded checksum against the world's. Returns how many turns ran.
    pub fn play(&self, world: &mut World<'_>) -> Result<u32, Error> {
        let turns = self.play_with(world, &mut ())?;
        assert!(world.tick() >= turns, "every turn grants a tick");
        assert_eq!(world.tick() == 0, turns == 0, "ticks run only in turns");
        Ok(turns)
    }

    /// Plays the replay into `world` with `players` thinking inside each tick, as the peers
    /// ran them (computer players, say); after each turn their checksum is the one the peers
    /// compared, which each recorded checksum is checked against.
    pub fn play_with(
        &self,
        world: &mut World<'_>,
        players: &mut dyn super::Players,
    ) -> Result<u32, Error> {
        let mut client = super::Client::new(0);
        let mut checksum_now = None;
        assert_eq!(world.tick(), 0, "a replay plays from the start");
        assert_eq!(self.bytes[..4], MAGIC, "parse checked it");
        let mut turns = 0u32;
        assert_eq!(world.tick(), 0, "a replay plays from the start");
        let mut records = self.records();
        // Every record takes bytes, so the file bounds the records.
        for _ in 0..=self.bytes.len() {
            let offset = u32::try_from(records.at).unwrap_or(u32::MAX);
            match records.next() {
                None => return Ok(turns),
                Some(Err(error)) => return Err(error),
                Some(Ok(Record::Turn(message))) => {
                    let before = world.tick();
                    client
                        .apply(message, world, players)
                        .map_err(|error| Error::Turn { offset, error })?;
                    checksum_now = Some(players.checksum(world));
                    assert!(world.tick() > before, "a turn grants ticks");
                    turns += 1;
                    assert!(turns as usize <= self.bytes.len(), "every turn took bytes");
                    assert_eq!(client.turn(), turns);
                }
                Some(Ok(Record::Agreed { turn, checksum })) => {
                    let played = checksum_now.unwrap_or(0);
                    if turns.checked_sub(1) != Some(turn) || checksum_now != Some(checksum) {
                        return Err(Error::Mismatch { turn, recorded: checksum, played });
                    }
                    assert_eq!(played, checksum, "the peers' checksum, played back");
                    assert!(turn < turns, "an agreement follows its turn");
                }
                Some(Ok(Record::Skipped(skipped))) => players.skip(world, skipped),
                Some(Ok(Record::Network(_))) => return Err(Error::OverTheNetwork { offset }),
                Some(Ok(Record::Settings(_) | Record::Arguments(_))) => {}
            }
        }
        unreachable!("records take bytes")
    }
}

#[derive(Debug)]
pub struct Records<'a> {
    bytes: &'a [u8],
    at: usize,
    failed: bool,
}

impl<'a> Iterator for Records<'a> {
    type Item = Result<Record<'a>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed || self.at == self.bytes.len() {
            return None;
        }
        let offset = u32::try_from(self.at).unwrap_or(u32::MAX);
        let before = self.at;
        let record = self.record(offset);
        self.failed = record.is_err();
        assert!(self.at <= self.bytes.len());
        assert!(self.failed || self.at > before, "a record takes bytes");
        Some(record)
    }
}

impl<'a> Records<'a> {
    fn record(&mut self, offset: u32) -> Result<Record<'a>, Error> {
        let truncated = Error::Truncated { offset };
        let kind = *self.bytes.get(self.at).ok_or(truncated)?;
        let body = self.bytes.get(self.at + 1..).ok_or(truncated)?;
        let word = |at: usize| -> Result<u32, Error> {
            let field = body.get(at..at + 4).ok_or(truncated)?;
            Ok(u32::from_le_bytes([field[0], field[1], field[2], field[3]]))
        };
        let record = match kind {
            1 => {
                let length = word(0)?;
                if length > wire::TURN_BYTES_MAX {
                    return Err(Error::Malformed { offset });
                }
                let message = body.get(4..4 + length as usize).ok_or(truncated)?;
                self.at += 1 + 4 + message.len();
                Record::Turn(message)
            }
            2 => {
                let (turn, high, low) = (word(0)?, word(8)?, word(4)?);
                self.at += 13;
                Record::Agreed { turn, checksum: u64::from(high) << 32 | u64::from(low) }
            }
            4 => {
                let kind = *body.first().ok_or(truncated)?;
                let skipped = Skipped::of(kind).ok_or(Error::Malformed { offset })?;
                self.at += 2;
                Record::Skipped(skipped)
            }
            3 | 5 | 6 => {
                let length = word(0)?;
                let length_max =
                    if kind == 5 { replay_network::STEP_BYTES_MAX } else { SETTINGS_BYTES_MAX };
                if length > length_max {
                    return Err(Error::Malformed { offset });
                }
                let text = body.get(4..4 + length as usize).ok_or(truncated)?;
                self.at += 1 + 4 + text.len();
                match kind {
                    3 => Record::Settings(text),
                    5 => Record::Network(text),
                    _ => Record::Arguments(text),
                }
            }
            _ => return Err(Error::Malformed { offset }),
        };
        assert!(self.at <= self.bytes.len());
        assert!(matches!(kind, 1..=6));
        Ok(record)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A settings record reads back as written between the header and the first checksum, a
    /// version 3 replay (which has none) still reads, and other versions and an overlong
    /// settings text are refused.
    #[test]
    fn settings_record_and_versions() {
        let mut bytes = [0u8; 64];
        let header = Header { seed: 7, players: 3, setup: 0x1234 };
        let mut length = encode_header(&header, &mut bytes) as usize;
        length +=
            encode_settings(b"scenario x.scn, player 1", &mut bytes[length..]).unwrap() as usize;
        length += encode_agreed(0, 9, &mut bytes[length..]) as usize;
        let replay = Replay::parse(&bytes[..length]).unwrap();
        assert_eq!(replay.header, header);
        let records: [Option<Result<Record<'_>, Error>>; 3] = {
            let mut iter = replay.records();
            [iter.next(), iter.next(), iter.next()]
        };
        assert_eq!(records[0], Some(Ok(Record::Settings(b"scenario x.scn, player 1"))));
        assert_eq!(records[1], Some(Ok(Record::Agreed { turn: 0, checksum: 9 })));
        assert_eq!(records[2], None, "nothing after");
        bytes[4..8].copy_from_slice(&3u32.to_le_bytes());
        assert!(Replay::parse(&bytes[..length]).is_ok(), "version 3 reads");
        bytes[4..8].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(Replay::parse(&bytes[..length]).map(|r| r.header), Err(Error::NotAReplay));
        let long = [b'x'; SETTINGS_BYTES_MAX as usize + 1];
        assert_eq!(encode_settings(&long, &mut [0u8; 8192]), None, "too long to keep");
        assert_eq!(encode_settings(b"abc", &mut [0u8; 7]), None, "no room");
    }

    /// A header reads back as written (the seed, the players, the 64-bit setup), a short file or
    /// a wrong magic is no replay, and versions 3, the oldest read, to 8, the current, are
    /// accepted while 2 and 9 are not.
    #[test]
    fn the_header_round_trips_and_damage_is_refused() {
        let header = Header { seed: 0xdead_beef, players: 8, setup: 0x0123_4567_89ab_cdef };
        let mut bytes = [0u8; HEADER_BYTES as usize];
        assert_eq!(encode_header(&header, &mut bytes), HEADER_BYTES);
        assert_eq!(bytes[..4], *b"EERP");
        assert_eq!(Replay::parse(&bytes).unwrap().header, header);
        assert!(Replay::parse(&bytes).unwrap().records().next().is_none(), "no records");
        let short = &bytes[..HEADER_BYTES as usize - 1];
        assert_eq!(Replay::parse(short).map(|r| r.header), Err(Error::NotAReplay));
        let mut wrong = bytes;
        wrong[0] = b'X';
        assert_eq!(Replay::parse(&wrong).map(|r| r.header), Err(Error::NotAReplay));
        for (version, ok) in [(2u32, false), (3, true), (5, true), (7, true), (8, true), (9, false)]
        {
            let mut bytes = bytes;
            bytes[4..8].copy_from_slice(&version.to_le_bytes());
            assert_eq!(Replay::parse(&bytes).is_ok(), ok, "version {version}");
        }
    }

    /// Turn, agreed-checksum and settings records read back in order; a 64-bit checksum keeps
    /// both its words (the low word first on the wire).
    #[test]
    fn records_read_back_in_order() {
        let mut bytes = [0u8; 128];
        let header = Header { seed: 1, players: 2, setup: 3 };
        let mut at = encode_header(&header, &mut bytes) as usize;
        at += encode_turn(b"turn-bytes", &mut bytes[at..]).unwrap() as usize;
        at += encode_agreed(7, 0x1122_3344_5566_7788, &mut bytes[at..]) as usize;
        at += encode_turn(b"", &mut bytes[at..]).unwrap() as usize;
        let replay = Replay::parse(&bytes[..at]).unwrap();
        let mut records = replay.records();
        assert_eq!(records.next(), Some(Ok(Record::Turn(b"turn-bytes"))));
        assert_eq!(
            records.next(),
            Some(Ok(Record::Agreed { turn: 7, checksum: 0x1122_3344_5566_7788 }))
        );
        assert_eq!(records.next(), Some(Ok(Record::Turn(b""))), "an empty turn is a record");
        assert_eq!(records.next(), None);
        assert_eq!(
            bytes[HEADER_BYTES as usize + 20..HEADER_BYTES as usize + 24],
            [0x88, 0x77, 0x66, 0x55]
        );
    }

    /// A record cut short is `Truncated` at its offset, an unknown kind or an overlong length
    /// is `Malformed`, and either ends the iteration (a failed reader reads no further).
    #[test]
    fn a_damaged_record_ends_the_records() {
        let header = Header { seed: 1, players: 2, setup: 3 };
        let mut bytes = [0u8; 64];
        let start = encode_header(&header, &mut bytes) as usize;
        let mut cut = bytes;
        let length = start + encode_agreed(1, 2, &mut cut[start..]) as usize;
        let replay = Replay::parse(&cut[..length - 1]).unwrap();
        let mut records = replay.records();
        let offset = u32::try_from(start).unwrap();
        assert_eq!(records.next(), Some(Err(Error::Truncated { offset })));
        assert_eq!(records.next(), None, "failed readers stop");
        let mut unknown = bytes;
        unknown[start] = 9;
        let replay = Replay::parse(&unknown[..start + 13]).unwrap();
        assert_eq!(replay.records().next(), Some(Err(Error::Malformed { offset })));
        let mut long = bytes;
        long[start] = 1;
        long[start + 1..start + 5].copy_from_slice(&(wire::TURN_BYTES_MAX + 1).to_le_bytes());
        let replay = Replay::parse(&long[..start + 5]).unwrap();
        assert_eq!(
            replay.records().next(),
            Some(Err(Error::Malformed { offset })),
            "a turn too long"
        );
        let mut settings = bytes;
        settings[start] = 3;
        settings[start + 1..start + 5].copy_from_slice(&(SETTINGS_BYTES_MAX + 1).to_le_bytes());
        let replay = Replay::parse(&settings[..start + 5]).unwrap();
        assert_eq!(
            replay.records().next(),
            Some(Err(Error::Malformed { offset })),
            "settings too long"
        );
    }

    /// The records of version 7 read back as written: what was skipped, a network step and the
    /// start's words; a kind of skip nobody writes, and a step longer than any, are malformed, and
    /// a skip with its byte missing is cut short.
    #[test]
    fn the_records_of_version_7_read_back() {
        let mut bytes = [0u8; 128];
        let start = encode_header(&Header { seed: 1, players: 2, setup: 3 }, &mut bytes) as usize;
        let mut at = start;
        at += encode_arguments(b"--player\n2", &mut bytes[at..]).unwrap() as usize;
        at += encode_skipped(Skipped::Cinematic, &mut bytes[at..]) as usize;
        at += encode_network(&Step::Tick, &mut bytes[at..]).unwrap() as usize;
        at += encode_skipped(Skipped::Message, &mut bytes[at..]) as usize;
        let mut records = Replay::parse(&bytes[..at]).unwrap().records();
        assert_eq!(records.next(), Some(Ok(Record::Arguments(b"--player\n2"))));
        assert_eq!(records.next(), Some(Ok(Record::Skipped(Skipped::Cinematic))));
        let Some(Ok(Record::Network(step))) = records.next() else { panic!("a step") };
        assert_eq!(replay_network::decode(step), Some(Step::Tick));
        assert_eq!(records.next(), Some(Ok(Record::Skipped(Skipped::Message))));
        assert_eq!(records.next(), None);
        let offset = u32::try_from(start).unwrap();
        let first = |body: &[u8]| {
            let mut bytes = bytes;
            bytes[start..start + body.len()].copy_from_slice(body);
            let records = Replay::parse(&bytes[..start + body.len()]).unwrap().records().next();
            records.map(|r| r.map(|_| ()))
        };
        assert_eq!(first(&[4, 3]), Some(Err(Error::Malformed { offset })));
        assert_eq!(first(&[4]), Some(Err(Error::Truncated { offset })));
        let long = (replay_network::STEP_BYTES_MAX + 1).to_le_bytes();
        let long = [5, long[0], long[1], long[2], long[3]];
        assert_eq!(first(&long), Some(Err(Error::Malformed { offset })));
        assert_eq!(encode_network(&Step::Tick, &mut [0u8; 4]), None, "no room");
    }

    /// Encoders write nothing and say so when the buffer cannot hold the record: a turn needs
    /// five bytes more than its message, settings the same.
    #[test]
    fn an_encoder_refuses_a_buffer_that_is_too_small() {
        assert_eq!(encode_turn(b"abcd", &mut [0u8; 8]), None);
        assert_eq!(encode_turn(b"abcd", &mut [0u8; 9]), Some(9));
        assert_eq!(encode_settings(b"abcd", &mut [0u8; 8]), None);
        assert_eq!(encode_settings(b"abcd", &mut [0u8; 9]), Some(9));
        let mut out = [0u8; 13];
        assert_eq!(encode_agreed(5, 6, &mut out), 13);
        assert_eq!(out[0], 2);
    }
}
