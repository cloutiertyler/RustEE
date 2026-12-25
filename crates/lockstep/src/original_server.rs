//! The port as the original's host of a game (`NESynchronousServer` in `Low-Level Engine.dll`
//! with the game's `EEServer`), for originals and port clients alike to join and play
//! (`notes/neoee_host.md`). Where the fidelity harness's puppet (`original_host`) drives
//! one
//! client and plays no player, this host plays block 0 itself, seats every human block the room
//! handed over, orders everyone's inputs into communications ticks, compares their checksums,
//! and runs the pauses, leaves and drops as the original's server does.
//!
//! The sequence, by phase:
//!
//! - **Joining** (`EEHost::HandleClientConnectionRequest` 004c26ff, WON mode): a connection
//!   request (0x22) is checked (version, content, started) and matched by name to a human
//!   block; the client gets the next free network slot and a 0x23 with result 1, then the
//!   options (0xa9), the sixteen blocks (0x5b), its block again for every occupied slot and a
//!   0x23 with result 0, in pre-game ticks. Before the game the host pings (0x29 every 3 s).
//! - **Loading** ([`Server::start_loading`]): 0x5d to everyone; each client's 0x5e names the
//!   world player it loaded; when every human is in, a 0x6a per human world player
//!   (`FUN_004c483a`) and 0x97; when every 0x98 is in, 0x2d.
//! - **Running**: each send period a tick granting [`Config::grant`] physics ticks at
//!   [`Config::rate`], with the queued inputs; a checksum asked from tick
//!   [`CHECKSUM_FIRST`] while more than one person plays. The host runs every tick it sends
//!   ([`Heard::tick`]).
//!
//! The rest is `original_server_game`: the lag handling, the vote, pauses and removals, and a
//! migrated host's wait.
//!
//! Pure: time passes as an argument, datagrams come in opened from a caller's peer handle and
//! go out unsealed through an [`Outbox`] to a peer or to network slots.

use crate::original_engine::{self as engine, EVERYONE, Engine, FROM_HOST, Route};
use crate::original_game;
use crate::original_join::{self, ALREADY_STARTED, DIFFERENT_DATA, NO_ROOM, WRONG_VERSION};
use crate::original_lobby::{self as lobby, BLOCKS, GameOptions, Lobby, PlayerInformation};
use crate::original_migration::{self as migration, Reconnects, Seat};

/// The longest datagram either side reads (the client's receive buffer).
pub const DATAGRAM_BYTES_MAX: u32 = engine::CLIENT_RECEIVE_BYTES_MAX;
/// The longest tick the original host builds (`SendCommunicationsTick`, 0x23f).
pub const TICK_BYTES_MAX: u32 = 0x23f;
/// The longest input a tick carries, alone in it: `SendCommunicationsTick` (lle:10054ab8) packs
/// the next input while the tick, the input and 0x1c more stay within 0x23f.
pub const INPUT_BYTES_MAX: u32 = TICK_BYTES_MAX - TICK_HEADER_BYTES - TICK_SLACK_BYTES;
const _: () = assert!(engine::HOST_RECEIVE_BYTES_MAX <= INPUT_BYTES_MAX, "a client's fits");
/// The room a tick leaves when packing inputs (`SendCommunicationsTick`: an input goes while
/// the tick, it and 0x1c bytes fit 0x23f).
pub(crate) const TICK_SLACK_BYTES: u32 = 0x1c;
/// A tick's fixed fields.
pub(crate) const TICK_HEADER_BYTES: u32 = 13;
/// Inputs waiting for a tick, in bytes: a join's burst for every slot, and a game's orders while
/// everyone waits most of a minute for a silent client (the original's list has no bound).
pub const QUEUE_BYTES: u32 = 65_536;
/// What of it people's inputs leave free, so that the server's own messages (a removal above
/// all, which every peer must have) always find room.
pub(crate) const QUEUE_RESERVED_BYTES: u32 = 4 * TICK_BYTES_MAX;
/// Datagrams one call may write.
pub const OUTBOX_DATAGRAMS: u32 = 8;
/// The PT count of a pre-game tick.
pub const PRE_GAME: u8 = 0xff;
/// Network slots a client may hold, 1 to 15 (the server's `+0x1fc`, 16 players, less the
/// host's 0xfe). The original numbers its first client 0: TCP Protocol.dll's `NPIMReceiveFrom`
/// (1000264c, the protocol table's `+0x50`) gives a new address the next index of a list that
/// starts empty and only grows, and a player's network slot (`+0x464`) keeps -1 for none and
/// -2 for the host, so 0 is a client's **[sure]**. **[port: the port's server numbers from 1,
/// keeping 0 free; a joiner takes whatever slot the 0x23 names (`EEClient::HandleMessage`
/// 004b0580), which a live run with NeoEE checks, `notes/neoee_join.md` 9]**.
pub const CLIENT_SLOTS: u8 = 15;
/// A world's players: nature's, and one for each of the sixteen blocks, which a scenario may
/// fill.
pub const WORLD_PLAYERS: u8 = BLOCKS + 1;
/// The game messages whose class answers `GetCanSendWhilePaused` (virtual slot 2, `+0x08`)
/// with 1 (`004b129c`: `mov al, 1; ret`), read from every message class's vtable in the user's
/// `Empire Earth.exe`: the selections (0x48 to 0x4b, 0x4e to 0x50, 0x76, 0x96, saved groups 0x82
/// and 0x84), tribute 0x44, in-game chat 0x7d and its target 0xa1, 0xa2, the stance 0x99,
/// resources 0x9b, resigning 0xa3, the civilization upgrades 0x7e and 0x7f, and the session's
/// own (0x5b, 0x5d, 0x5e, 0x64, 0x71, 0x7a, 0x91, 0x97, 0x98, 0x9a, 0xaa). Every other class
/// keeps `NEMessage::GetCanSendWhilePaused` (lle:10008103, `xor al, al`): the orders, and the
/// lobby's chat 0x5a too.
pub const SENT_WHILE_PAUSED: [u8; 31] = [
    0x44, 0x48, 0x49, 0x4a, 0x4b, 0x4e, 0x4f, 0x50, 0x5b, 0x5d, 0x5e, 0x64, 0x71, 0x76, 0x7a, 0x7d,
    0x7e, 0x7f, 0x82, 0x84, 0x91, 0x96, 0x97, 0x98, 0x99, 0x9a, 0x9b, 0xa1, 0xa2, 0xa3, 0xaa,
];
const _: () = assert!(SENT_WHILE_PAUSED[0] == 0x44 && SENT_WHILE_PAUSED[30] == 0xaa);
/// The first communications tick that asks for a checksum, and the period after it
/// (`NESynchronousServer` `+0x184` 40, `+0x180` 1).
pub const CHECKSUM_FIRST: u32 = 40;
/// The default send interval (`+0x19c`, 350 ms).
pub const SEND_INTERVAL_MS: u32 = 350;
/// The 0x29 period before the game (`SendCommunicationsTick`: more than 3000 ms).
pub const PING_PERIOD_MS: u32 = migration::PING_PERIOD_MS;
/// The engine messages this module reads or writes besides `original_engine`'s.
pub const PAUSE: u8 = 0x33;
pub const PAUSE_RESPONSE: u8 = 0x34;
pub const UNPAUSE: u8 = 0x35;
pub const UNPAUSE_RESPONSE: u8 = 0x36;
pub const REQUEST_PAUSE: u8 = 0x39;
/// The game's vote messages, which `EEServer::FilterPlayerInput` (004c3b92) handles itself
/// instead of queueing, and its 0x9a.
pub const START_VOTE: u8 = 0x41;
pub const CAST_VOTE: u8 = 0x42;
const FILTERED: u8 = 0x9a;
/// The longest name, version and address kept from a request.
pub const NAME_BYTES_MAX: u32 = 64;
const VERSION_BYTES_MAX: u32 = engine::TEXT_BYTES_MAX;
/// A block whose kind is a person's: 1 playing, 2 observing.
const BLOCK_OBSERVER: u32 = 2;

const _: () = assert!(TICK_BYTES_MAX < DATAGRAM_BYTES_MAX);
const _: () = assert!(QUEUE_BYTES > CLIENT_SLOTS as u32 * TICK_BYTES_MAX);
const _: () = assert!(CLIENT_SLOTS < 16, "a slot mask holds them");

/// Where a datagram goes: a peer not yet in a slot (a refusal), or network slots by mask (bit
/// `s` for slot `s`; [`Server::peer`] says each slot's peer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    Peer(u32),
    Slots(u16),
}

/// Datagrams to send, unsealed, in order.
#[derive(Clone, Debug)]
pub struct Outbox {
    pub datagrams: [[u8; DATAGRAM_BYTES_MAX as usize]; OUTBOX_DATAGRAMS as usize],
    pub lengths: [u32; OUTBOX_DATAGRAMS as usize],
    pub to: [To; OUTBOX_DATAGRAMS as usize],
    pub count: u32,
}

impl Default for Outbox {
    fn default() -> Outbox {
        Outbox {
            datagrams: [[0; DATAGRAM_BYTES_MAX as usize]; OUTBOX_DATAGRAMS as usize],
            lengths: [0; OUTBOX_DATAGRAMS as usize],
            to: [To::Slots(0); OUTBOX_DATAGRAMS as usize],
            count: 0,
        }
    }
}

impl Outbox {
    /// The datagrams written and where each goes, in order.
    pub fn iter(&self) -> impl Iterator<Item = (To, &[u8])> {
        assert!(self.count <= OUTBOX_DATAGRAMS, "within the outbox");
        assert!(self.lengths.iter().all(|l| *l <= DATAGRAM_BYTES_MAX), "each fits");
        let count = crate::index(self.count);
        let datagrams = self.datagrams[..count].iter().zip(&self.lengths);
        self.to[..count].iter().copied().zip(datagrams.map(|(d, l)| &d[..crate::index(*l)]))
    }

    /// Writes a copy of `bytes` for `to`. A full outbox drops it: every datagram the server
    /// writes is resent or repeated by a later call, as the original's guaranteed delivery
    /// repeats them.
    pub(crate) fn push(&mut self, to: To, bytes: &[u8]) {
        let length = u32::try_from(bytes.len()).expect("a datagram");
        assert!(length <= DATAGRAM_BYTES_MAX, "within a datagram");
        assert!(length >= engine::HEADER_BYTES, "a header");
        if self.count >= OUTBOX_DATAGRAMS || to == To::Slots(0) {
            return;
        }
        let at = crate::index(self.count);
        self.datagrams[at][..bytes.len()].copy_from_slice(bytes);
        (self.lengths[at], self.to[at]) = (length, to);
        self.count += 1;
    }
}

/// The game the host starts and how it paces it.
#[derive(Clone, Copy, Debug)]
pub struct Config<'a> {
    /// The 0xa9: the room's options at the hand-over (`Room::game_options`).
    pub options: GameOptions<'a>,
    /// The sixteen blocks at the hand-over (`Room::player_block`); block 0 is the host's. The
    /// names are the narrow ones the 0x22's carry.
    pub blocks: [PlayerInformation<'a>; BLOCKS as usize],
    /// The synchronized generator's seed (0x5d).
    pub seed: u32,
    /// The host's address as text (its 0x6a).
    pub host_address: &'a [u8],
    /// The version string and content checksum joiners must send (`EEHost` compares both).
    pub version: &'a [u8],
    pub content: u32,
    /// Physics ticks per second (the tick's rate byte) and physics ticks per tick at
    /// `interval_ms`; a longer interval grants what it covers (`Server::granted`).
    pub rate: u8,
    pub grant: u8,
    /// The send interval in milliseconds (`+0x19c`), which lag raises
    /// (`TuneForSlowNetwork`).
    pub interval_ms: u32,
    /// The number of the first communications tick (the 0x23 tells joiners).
    pub first_number: u32,
}

/// A game tick the host runs itself, as every client does: the inputs, then the physics
/// ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tick {
    pub number: u32,
    pub ticks: u8,
    pub rate: u8,
    /// Checksum the world before the inputs and report it ([`Server::checksummed`]).
    pub checksum: bool,
    pub dump: bool,
    pub count: u8,
    pub inputs: [u8; DATAGRAM_BYTES_MAX as usize],
    pub length: u32,
}

impl Tick {
    /// The tick as the executor runs it (`original_feed::Feed::run`).
    pub fn turn(&self) -> crate::original_feed::Turn<'_> {
        assert!(self.ticks != PRE_GAME, "a game tick");
        assert!(self.count > 0 || self.inputs().is_empty(), "inputs or none");
        crate::original_feed::Turn {
            rate: self.rate,
            grant: self.ticks,
            checksum: self.checksum,
            dump: self.dump,
            count: self.count,
            inputs: self.inputs(),
        }
    }

    /// The tick's inputs, back to back.
    pub fn inputs(&self) -> &[u8] {
        assert!(self.length <= TICK_BYTES_MAX, "a tick's inputs");
        assert!(self.count > 0 || self.length == 0, "inputs or none");
        &self.inputs[..crate::index(self.length)]
    }
}

/// Why a player was removed (a 0x2b's fields).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Removal {
    /// The network slot (0xfe the host).
    pub slot: u8,
    pub out_of_sync: bool,
    pub exiting: bool,
    pub booted: bool,
}

/// The outcome of a checksum vote (`LogChecksumResponse` lle:10054154).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vote {
    /// The communications tick voted on.
    pub number: u32,
    /// Slots out of sync, by mask (bit `s` for slot `s`; bit 0 the host).
    pub out_of_sync: u16,
}

/// What one call reported.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    /// A peer was admitted to a network slot for a block.
    pub joined: Option<(u32, u8, u8)>,
    /// The player just admitted was marked as one that cannot host, by slot
    /// ([`Server::pass_over`]).
    pub passed_over: Option<u8>,
    /// A peer's request was refused with a result.
    pub refused: Option<(u32, i32)>,
    /// A client's join is complete: its 0x23 with result 0 was acknowledged.
    pub complete: Option<u8>,
    /// A client loaded as a world player (0x5e).
    pub loaded: Option<(u8, u8)>,
    /// Every client is on the game screen; the start went out.
    pub starting: bool,
    /// The host runs the start of the game: one draw from the synchronized generator.
    pub start: bool,
    /// The host runs this game tick.
    pub tick: Option<Tick>,
    /// A vote found players out of sync.
    pub vote: Option<Vote>,
    /// A client reported its checksum: its slot, the tick and the value.
    pub reported: Option<(u8, u32, u32)>,
    /// Everyone reported the same checksum for this tick.
    pub agreed: Option<u32>,
    /// A player was removed; its 0x2b is queued for everyone.
    pub removed: Option<Removal>,
    /// A client asked for a pause (0x39), by slot.
    pub pause_request: Option<u8>,
    /// The game is now paused (true) or running again (false): everyone answered.
    pub paused: Option<bool>,
    /// A migrated game resumed.
    pub resumed: bool,
    /// Who lags, as everyone was told (0xa8, `EEServer::ReportLaggers` 004c470e): the world
    /// players, a bit each from player 1, and whether a tick was resent to them.
    pub lag: Option<(u16, bool)>,
    /// The host's own copy of the save request that went out before this tick
    /// (`FUN_1004feae` hands the host's client the message as it sends it): save it now,
    /// between the ticks.
    pub save_request: Option<SaveRequest>,
}

/// A save request (0x64) as the host holds it: its bytes, as `crate::original_save::write`
/// makes them, and its wait id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SaveRequest {
    pub bytes: [u8; crate::original_save::REQUEST_BYTES_MAX as usize],
    pub length: u32,
    pub wait_id: u32,
}

const _: () = assert!(crate::original_save::REQUEST_BYTES_MAX <= DATAGRAM_BYTES_MAX);

impl SaveRequest {
    /// The request's bytes.
    pub fn message(&self) -> &[u8] {
        let message = &self.bytes[..crate::index(self.length)];
        assert!(self.length <= crate::original_save::REQUEST_BYTES_MAX, "a bounded request");
        assert_eq!(message.get(1), Some(&crate::original_save::LOAD_OR_SAVE), "a request");
        message
    }
}

/// The host's phases (the server's `+0x174` 0 before the game, 3 running, 4 paused; the
/// migrated host's wait).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    Joining,
    Loading,
    MainScreen,
    Starting,
    Running,
    Paused,
    Reconnecting,
}

/// A client in a network slot.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Client {
    pub(crate) peer: u32,
    pub(crate) block: u8,
    pub(crate) name: [u8; NAME_BYTES_MAX as usize],
    pub(crate) name_length: u8,
    pub(crate) version: [u8; VERSION_BYTES_MAX as usize],
    pub(crate) version_length: u8,
    pub(crate) address: [u8; NAME_BYTES_MAX as usize],
    pub(crate) address_length: u8,
    pub(crate) firewalled: bool,
    /// The world player its 0x5e named, 0 before.
    pub(crate) player: u8,
    pub(crate) on_screen: bool,
    /// The number of the tick holding its join's 0x23 with result 0, until acknowledged.
    pub(crate) completing: Option<u32>,
    /// It has acknowledged a tick, so the answer that seated it (0x23 or 0x38) arrived.
    pub(crate) answering: bool,
    /// What its checksum reports' numbers lack of the host's, wrapping: a player back with a
    /// migrated host goes on counting from its own count ([`Server::reconnection`]).
    pub(crate) lacking: u32,
}

impl Client {
    pub(crate) fn address(&self) -> &[u8] {
        assert!(u32::from(self.address_length) <= NAME_BYTES_MAX, "bounded");
        &self.address[..usize::from(self.address_length)]
    }
}

/// The last tick sent, kept until every slot it went to has acknowledged it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sent {
    pub(crate) bytes: [u8; DATAGRAM_BYTES_MAX as usize],
    pub(crate) length: u32,
    pub(crate) number: u32,
    /// The server's clock as it first went (the record's `+0x10`, lle:100500be): a resend
    /// leaves it, so an answer to one is timed from here.
    pub(crate) sent_ms: u32,
    /// The slots it went to, and those that acknowledged it.
    pub(crate) sent_to: u16,
    pub(crate) acknowledged: u16,
}

impl Sent {
    pub(crate) fn missing(&self) -> u16 {
        let missing = self.sent_to & !self.acknowledged;
        assert!(missing & !self.sent_to == 0, "only slots it went to");
        missing
    }
}

/// The dump's tick owed to the clients a vote removed. They leave their slots in the call that
/// sends it, so it goes to them by peer; and as nothing later tells the host whether it came, it
/// is repeated until they answer **[port: the original sends it before `UnregisterSlot`, by
/// guaranteed delivery]**. Without it a removed NeoEE writes no dump of the state that differed.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Parting {
    /// The clients' peers by the slots they had, until each answers.
    pub(crate) peers: [Option<u32>; 16],
    /// The tick before, when one of them had not acknowledged it, and the dump's.
    pub(crate) ticks: [Option<Sent>; 2],
    pub(crate) number: u32,
    /// Milliseconds since it last went, and the times it may still go.
    pub(crate) since_ms: u32,
    pub(crate) left: u8,
}

/// A send-to-all-and-wait message (`SendToAllAndWait` lle:10054e7c, its two numbers the
/// period between resends and how many): a pause or an unpause, sent with the tick's number as
/// its id, resent every [`WAIT_RETRY_MS`] to whoever has not answered, [`WAIT_RETRIES_MAX`]
/// times, then the laggers are booted; or a save request (0x64), answered by each client's 0x9a
/// with its wait id, waited for [`SAVE_RETRY_MS`] at a time, [`SAVE_RETRIES_MAX`] times
/// (`SendToAllAndWaitThenFlag_005d60ae`, `AutoSaveGame_00545b79`: 15,000 and 12).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Waiting {
    pub(crate) kind: u8,
    pub(crate) id: u32,
    pub(crate) bytes: [u8; 12],
    pub(crate) sent_to: u16,
    pub(crate) answered: u16,
    pub(crate) waited_ms: u32,
    pub(crate) retries: u32,
    pub(crate) retry_ms: u32,
    pub(crate) retries_max: u32,
    /// The interval before the wait (`Main`'s case 5 keeps it in `local_14`).
    pub(crate) interval_ms: u32,
}

pub const WAIT_RETRY_MS: u32 = 3_000;
pub const WAIT_RETRIES_MAX: u32 = 40;
pub const SAVE_RETRY_MS: u32 = crate::original_save::WAIT_MILLISECONDS;
pub const SAVE_RETRIES_MAX: u32 = 12;
/// The interval while waiting with more than one player (`Main`'s case 5).
pub const WAITING_INTERVAL_MS: u32 = 3_000;

/// The checksums reported for one tick (`+0xb4`, a map by tick of value and slot pairs).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ballot {
    pub(crate) number: u32,
    pub(crate) values: [u32; 16],
    pub(crate) slots: [u8; 16],
    pub(crate) count: u8,
}

pub(crate) const BALLOTS: usize = 16;

/// How many response times a client's average is taken over (lle:1004f6a9).
pub(crate) const RESPONSES: u32 = 10;

/// How long a client takes to answer a tick (lle:1004f6a9, its `+0x28` the average and the ten
/// words from `+0` the times): an average over the last [`RESPONSES`] answers, worked out anew
/// only as the ring starts again, so from the times before the answer that starts it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Responses {
    times_ms: [u32; RESPONSES as usize],
    /// Answers so far in this round of the ring, 0 before the first.
    count: u32,
    pub(crate) average_ms: u32,
}

impl Responses {
    /// An answer `time_ms` after its tick was first sent.
    pub(crate) fn answered(&mut self, time_ms: u32) {
        if self.count == 0 || self.count == RESPONSES {
            let sum = self.times_ms.iter().fold(0u32, |sum, time| sum.wrapping_add(*time));
            (self.average_ms, self.count) = (sum / RESPONSES, 0);
        }
        self.times_ms[crate::index(self.count)] = time_ms;
        self.count += 1;
        assert!(self.count >= 1, "counted");
        assert!(self.count <= RESPONSES, "within the ring");
    }
}

/// The lag handling's counters (`TuneForSlowNetwork` lle:100551b1: `+0x1d4` the state,
/// `+0x1d8`, `+0x1dc`, `+0x1e0`, `+0x1e4`, `+0x1ec`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Lag {
    pub(crate) state: u8,
    pub(crate) late: u32,
    pub(crate) tries: u32,
    pub(crate) rounds: u32,
    /// How often the interval went to its maximum, less how often it shrank since (`+0x1e4`).
    pub(crate) raises: u32,
    /// Periods a tick was late since the last one that went (`+0x1ec`).
    pub(crate) events: u32,
    /// How long each client takes to answer, by slot.
    pub(crate) responses: [Responses; 16],
    /// The slots a resent tick still waits for, by mask, gathered anew each period (`+0xd0`).
    pub(crate) laggers: u16,
    /// The tick was resent, or its round ended without a boot (`+0x207`).
    pub(crate) resent: bool,
    /// The last period reported someone (`+0x204`), and the world players last reported, a bit
    /// each from player 1 (`EEServer` `+0x332`).
    pub(crate) told: bool,
    pub(crate) mask: u16,
}

/// The host.
#[derive(Clone, Debug)]
pub struct Server<'a> {
    pub(crate) config: Config<'a>,
    pub(crate) phase: Phase,
    pub(crate) clock_ms: u32,
    pub(crate) since_sent_ms: u32,
    /// Between two ticks now (`+0x198`): the configuration's, more while someone lags.
    pub(crate) interval_ms: u32,
    /// A tick or a message is held until everyone answers (`+0x4e5`), and then, once they have
    /// (the event `+0x13c`), the next tick goes at once.
    pub(crate) holding: bool,
    pub(crate) answered_all: bool,
    pub(crate) next_number: u32,
    pub(crate) next_checksum: u32,
    pub(crate) sent: Option<Sent>,
    pub(crate) queue: [u8; QUEUE_BYTES as usize],
    pub(crate) queued: u32,
    pub(crate) clients: [Option<Client>; 16],
    /// The host's own world player, once loaded.
    pub(crate) own_player: u8,
    /// People in the game (`+0x2c`) and whether more than one (`+0x2e`).
    pub(crate) players: u8,
    pub(crate) more_than_one: bool,
    /// The world's players, nature's included (`DAT_009183cc`), once the host's world is
    /// built; 0 before ([`Server::set_world_players`]).
    pub(crate) world_players: u8,
    pub(crate) last_ping_ms: u32,
    /// The tick that carried the 0x2d: the game runs once everyone acknowledged it.
    pub(crate) start_number: Option<u32>,
    pub(crate) lag: Lag,
    pub(crate) pending: Option<u8>,
    pub(crate) waiting: Option<Waiting>,
    /// A save request queued for the next tick, which sends it on its own before it, starting
    /// its wait; kept while the wait lasts, for the resends.
    pub(crate) pending_save: Option<SaveRequest>,
    pub(crate) sent_save: Option<SaveRequest>,
    pub(crate) ballots: [Option<Ballot>; BALLOTS],
    /// Slots a vote marked, removed after the next tick (`+0xc0`, `+0x203`).
    pub(crate) out_of_sync: Option<u16>,
    pub(crate) reconnects: Option<Reconnects>,
    pub(crate) seats: [Seat; WORLD_PLAYERS as usize],
    /// The host is out of its own game (removed or leaving), and the tick that told everyone,
    /// after which no other goes ([`Server::host_leaves`]).
    pub(crate) host_gone: bool,
    pub(crate) last_number: Option<u32>,
    /// The sixteen blocks as the host keeps them (`DAT_0091881c`): the hand-over's, changed by
    /// a kick or a leave before the game (`original_kick`).
    pub(crate) blocks: [PlayerInformation<'a>; BLOCKS as usize],
    /// The 0x23s that tell removed clients why, by slot, sent as datagrams at the next call
    /// (`original_kick`).
    pub(crate) farewells: [Option<crate::original_kick::Farewell>; 16],
    /// The dump's tick for the clients it removed, repeated until each answers it.
    pub(crate) parting: Option<Parting>,
    /// The vote on an edict (`+0x22c..+0x334`, `original_vote`).
    pub(crate) vote: crate::original_vote::Vote,
    /// Everyone's progress loading (0x94).
    pub(crate) percents: lobby::Percents,
}

impl<'a> Server<'a> {
    /// A host about to take joiners, its own block 0 seated.
    #[allow(clippy::large_stack_arrays, reason = "built once a game, no allocation")]
    pub fn new(config: Config<'a>) -> Server<'a> {
        assert!(config.rate > 0, "a rate of 0 divides by zero in the client");
        assert!(config.grant > 0 && config.grant < PRE_GAME, "a game tick grants ticks");
        assert!(config.first_number > 0, "a client's counter starts one below");
        assert!(config.interval_ms > 0, "a send period");
        let server = Server {
            config,
            phase: Phase::Joining,
            clock_ms: 0,
            since_sent_ms: 0,
            interval_ms: config.interval_ms,
            holding: false,
            answered_all: false,
            next_number: config.first_number,
            next_checksum: CHECKSUM_FIRST,
            sent: None,
            queue: [0; QUEUE_BYTES as usize],
            queued: 0,
            clients: [None; 16],
            own_player: 0,
            players: 1,
            more_than_one: false,
            world_players: 0,
            last_ping_ms: 0,
            start_number: None,
            lag: Lag::default(),
            pending: None,
            waiting: None,
            pending_save: None,
            sent_save: None,
            ballots: [None; BALLOTS],
            out_of_sync: None,
            reconnects: None,
            seats: [Seat { human: false, slot: migration::NO_SLOT, firewalled: false, out: false };
                WORLD_PLAYERS as usize],
            host_gone: false,
            last_number: None,
            blocks: config.blocks,
            farewells: [None; 16],
            parting: None,
            vote: crate::original_vote::Vote::default(),
            percents: lobby::Percents::default(),
        };
        assert_eq!(server.phase, Phase::Joining, "taking joiners");
        assert!(server.clients.iter().all(Option::is_none), "nobody yet");
        server
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// The game the host started from.
    pub fn config(&self) -> &Config<'a> {
        assert!(self.config.rate > 0, "a rate");
        assert!(self.config.grant > 0, "a grant");
        &self.config
    }

    /// The peer in network slot `slot`, if any.
    pub fn peer(&self, slot: u8) -> Option<u32> {
        let peer = self.clients.get(usize::from(slot)).and_then(|c| c.map(|c| c.peer));
        assert!(peer.is_none() || (1..=CLIENT_SLOTS).contains(&slot), "a client's slot");
        peer
    }

    /// The network slot of `peer`, if it holds one.
    pub fn slot_of(&self, peer: u32) -> Option<u8> {
        let at = self.clients.iter().position(|c| c.is_some_and(|c| c.peer == peer))?;
        let slot = u8::try_from(at).expect("sixteen entries");
        assert!((1..=CLIENT_SLOTS).contains(&slot), "a client's slot");
        Some(slot)
    }

    /// Every occupied client slot, by mask.
    pub fn slots(&self) -> u16 {
        let mut mask = 0u16;
        for (slot, client) in (0u16..).zip(&self.clients) {
            if client.is_some() {
                mask |= 1 << slot;
            }
        }
        assert_eq!(mask & 1, 0, "slot 0 is nobody's");
        mask
    }

    /// The world player network slot `slot` plays (0xfe the host), once loaded.
    pub fn player_of(&self, slot: u8) -> Option<u8> {
        if slot == FROM_HOST {
            return (self.own_player != 0).then_some(self.own_player);
        }
        let player = self.clients.get(usize::from(slot))?.map(|c| c.player)?;
        assert!(slot <= CLIENT_SLOTS, "a client's slot");
        (player != 0).then_some(player)
    }

    /// The world players a 0x6a seated, a bit each: all the people but those lost while the
    /// others loaded.
    pub fn seated_players(&self) -> u32 {
        let mut mask = 0u32;
        for (player, seat) in (0u32..).zip(&self.seats) {
            if seat.human && seat.slot != lobby::NO_SLOT {
                mask |= 1 << player;
            }
        }
        assert_eq!(mask & 1, 0, "nature sits nowhere");
        assert_eq!(mask >> WORLD_PLAYERS, 0, "sixteen players and nature");
        mask
    }

    /// Whether every human block but the host's has a client that completed its join.
    pub fn everyone_joined(&self) -> bool {
        let humans = (1..BLOCKS).filter(|b| self.human_block(*b)).count();
        let joined = self.clients.iter().flatten().filter(|c| c.completing.is_none()).count();
        assert!(joined <= usize::from(CLIENT_SLOTS), "bounded");
        joined >= humans
    }

    pub(crate) fn human_block(&self, index: u8) -> bool {
        let kind = self.blocks[usize::from(index)].kind;
        assert!(index < BLOCKS, "one of sixteen");
        kind == lobby::BLOCK_HUMAN || kind == BLOCK_OBSERVER
    }
}

/// Receiving.
impl Server<'_> {
    /// Takes an opened datagram from `peer`, whose address as text is `address`.
    pub fn receive(
        &mut self,
        peer: u32,
        datagram: &[u8],
        address: &[u8],
        out: &mut Outbox,
    ) -> Result<Heard, engine::Error> {
        let mut heard = Heard::default();
        let kind = *datagram.get(1).ok_or(engine::Error::Truncated)?;
        if datagram.len() < crate::index(engine::HEADER_BYTES) {
            return Err(engine::Error::Truncated);
        }
        // The original's host reads into 512 bytes (`ProcessPendingPlayerInputs` lle:10054652).
        // Winsock fails the read of a longer datagram, `NPIMReceiveFrom` (tcp:1000264c) returns
        // 1, and the host goes on without it: a chat line too long is said to nobody.
        if datagram.len() > crate::index(engine::HOST_RECEIVE_BYTES_MAX) {
            return Err(engine::Error::Trailing);
        }
        let Some(slot) = self.slot_of(peer) else {
            self.stranger(peer, kind, datagram, address, &mut heard, out)?;
            return Ok(heard);
        };
        match kind {
            PAUSE_RESPONSE | UNPAUSE_RESPONSE => self.answered(slot, kind, datagram, &mut heard),
            REQUEST_PAUSE => heard.pause_request = Some(slot),
            engine_kind if engine_kind < original_game::FIRST_GAME_KIND => {
                match engine::decode(datagram) {
                    Ok((_, message)) => self.engine_message(slot, &message, &mut heard, out),
                    // An engine message the host does not read is dropped.
                    Err(engine::Error::Kind) => {}
                    Err(error) => return Err(error),
                }
            }
            _ => self.player_input(slot, datagram, &mut heard),
        }
        self.pump(&mut heard, out);
        assert!(out.count <= OUTBOX_DATAGRAMS, "within the outbox");
        Ok(heard)
    }

    /// A datagram from a peer in no slot: a connection request, or a migrated host's
    /// reconnection request; anything else is dropped.
    fn stranger(
        &mut self,
        peer: u32,
        kind: u8,
        datagram: &[u8],
        address: &[u8],
        heard: &mut Heard,
        out: &mut Outbox,
    ) -> Result<(), engine::Error> {
        if kind == engine::TICK_RESPONSE {
            if let (_, Engine::TickResponse { number, .. }) = engine::decode(datagram)? {
                self.parted(peer, number);
            }
            return Ok(());
        }
        if kind != engine::CONNECTION_REQUEST && kind != engine::RECONNECTION_REQUEST {
            return Ok(());
        }
        let (_, message) = engine::decode(datagram)?;
        match message {
            Engine::ConnectionRequest { behind_firewall, version, player, content } => {
                let request = original_join::Request { version, content, player };
                self.admit(peer, &request, behind_firewall, address, heard, out);
            }
            Engine::ReconnectionRequest { tick, player } => {
                self.reconnection(peer, tick, player, address, heard, out);
            }
            _ => {}
        }
        assert!(out.count <= OUTBOX_DATAGRAMS, "within the outbox");
        Ok(())
    }

    /// The engine messages from a seated client.
    fn engine_message(
        &mut self,
        slot: u8,
        message: &Engine<'_>,
        heard: &mut Heard,
        out: &mut Outbox,
    ) {
        match *message {
            // A retry that crossed the response, or whose response was lost: answer it again,
            // as the seat is kept.
            Engine::ConnectionRequest { .. } | Engine::ReconnectionRequest { .. } => {
                self.welcome(slot, out);
            }
            Engine::TickResponse { number, count, messages, .. } => {
                self.acknowledge(slot, number, heard);
                self.response_inputs(slot, count, messages, heard);
            }
            Engine::WorldChecksumResponse { first, second } => {
                let number = self.reported(slot, first);
                self.reported_last(slot, number);
                heard.reported = Some((slot, number, second));
                self.log_checksum(number, second, slot, heard);
            }
            Engine::ConnectionCheckResponse { time } if self.phase < Phase::Running => {
                self.ping_answered(slot, time);
            }
            Engine::Disconnection { exiting } => self.left(slot, exiting, heard),
            _ => {}
        }
        assert!(out.count <= OUTBOX_DATAGRAMS, "within the outbox");
    }

    /// The inputs a 0x27 carries (`ProcessCommunicationsTickResponse` lle:100544f9): each
    /// goes the way a datagram's would.
    fn response_inputs(&mut self, slot: u8, count: u8, mut messages: &[u8], heard: &mut Heard) {
        // A count of 0 leaves whatever follows unread, as the original's loop reads `count`
        // inputs and no more; a client may send the bytes, so they are no invariant.
        if count == 0 {
            return;
        }
        for _ in 0..count {
            let Ok((message, rest)) = original_game::next(messages) else { return };
            messages = rest;
            self.player_input(slot, message, heard);
        }
        assert!(count > 0, "inputs were read");
    }

    /// A client's game message (`ProcessPendingPlayerInputs2`'s default case through
    /// `EEServer::FilterPlayerInput` 004c3b92): the lobby's answers move the start on, the
    /// votes and 0x9a are the host's own, and everything else is queued for the next tick
    /// from the slot it came from (the host sets the sender's slot itself, lle:10054652).
    fn player_input(&mut self, slot: u8, message: &[u8], heard: &mut Heard) {
        let Ok(size) = original_game::size(message) else { return };
        if crate::index(size) != message.len() {
            return;
        }
        match lobby::decode(message) {
            Ok((_, Lobby::StartLoadingResponse { player, .. })) => {
                self.client_loaded(slot, player, heard);
                return;
            }
            Ok((_, Lobby::LoadMainScreenResponse { .. })) => {
                self.client_on_screen(slot, heard);
                return;
            }
            Ok((route, Lobby::LoadPercent { first, percent })) => {
                // `FilterPlayerInput` keeps it, so the next tick tells everyone. Once the game
                // runs no loading screen is left to show it.
                if self.phase < Phase::Running {
                    self.percents.note(first, percent);
                    let route = Route { for_slot: route.for_slot, from_slot: slot };
                    self.enqueue_lobby(route, &Lobby::LoadPercent { first, percent });
                }
                return;
            }
            _ => {}
        }
        if message[1] == FILTERED {
            self.save_answered(slot, message, heard);
            return;
        }
        // `FilterPlayerInput` (004c3b92) queues what it does not take itself in every state;
        // the port's host takes a client's game messages once the start is on its way (the
        // 0x2d sent, the original's state 3), the lobby's own going through its WON room.
        if self.phase < Phase::Starting || !self.voted(slot, message) {
            return;
        }
        assert!(size <= INPUT_BYTES_MAX, "what the host reads fits a tick");
        let mut copy = [0u8; INPUT_BYTES_MAX as usize];
        copy[..message.len()].copy_from_slice(message);
        copy[3] = slot;
        self.enqueue_input(&copy[..message.len()]);
        assert!(slot <= CLIENT_SLOTS, "a client's slot");
        assert!(self.queued <= QUEUE_BYTES, "within the queue");
    }

    /// The host's vote counter: a proposal (0x41) opens a vote and goes on to everyone; a vote
    /// (0x42) is counted from the slot it came from and stops here. A result (0x43) is queued
    /// for everyone. Whether `message` is still to be queued. The votes waited for (`+0x1fd`)
    /// are the people in the game **[likely: the field's writer is the engine's]**.
    fn voted(&mut self, slot: u8, message: &[u8]) -> bool {
        let edict = || u16::from_le_bytes([message[5], message[6]]);
        let voters = u8::try_from(self.slots().count_ones()).expect("sixteen slots") + 1;
        // A proposal that closes the open vote can announce more than one result: each time
        // its default votes reach the voters again (004c4503 calling `CastVote` in a loop).
        let mut results = [None; 16];
        let mut count = 0;
        let mut announce = |enacted| {
            if let Some(slot) = results.get_mut(count) {
                *slot = Some(enacted);
                count += 1;
            }
        };
        match message[1] {
            // `StartVote` fills an open vote up to the world's players less one
            // (`DAT_009183cc`, nature's and the computers' included); with no world told, the
            // people and nature.
            START_VOTE => {
                let world = if self.world_players == 0 { voters + 1 } else { self.world_players };
                self.vote.start(edict(), u32::from(world), voters, &mut announce);
            }
            CAST_VOTE => self.vote.cast(slot, message[7], message[8], voters, &mut announce),
            _ => return true,
        }
        for enacted in results.iter().flatten() {
            self.enqueue(&enacted.encode());
        }
        assert!(voters >= 1, "the host at least");
        assert!(message.len() >= 7, "a vote message's edict");
        message[1] == START_VOTE
    }

    /// The host's own input (`ProcessLocalUserInput` lle:10054578, whose second argument is whom
    /// it is for): for everyone, or for the host alone when it is addressed so (a civilization
    /// request, `EECBEditableCivilization::Apply` 006651d9 with 0xfe); from slot
    /// 0xfe, queued for the next tick; while paused with others (`+0x2e` and `+0x2d`), only a
    /// message whose class's slot 2, `GetCanSendWhilePaused`, says so ([`SENT_WHILE_PAUSED`]).
    /// One longer than a tick carries is refused **[port]**: the original's host queues it, and
    /// since it never fits a tick, nothing queued after it is ever sent.
    pub fn input(&mut self, message: &[u8]) -> Result<(), original_game::Error> {
        let size = original_game::size(message)?;
        if crate::index(size) != message.len() {
            return Err(original_game::Error::Count);
        }
        let passes = SENT_WHILE_PAUSED.contains(&message[1]);
        if self.phase != Phase::Running && !(self.phase == Phase::Paused && passes) {
            return Ok(());
        }
        if size > INPUT_BYTES_MAX {
            return Err(original_game::Error::Count);
        }
        let mut copy = [0u8; INPUT_BYTES_MAX as usize];
        copy[..message.len()].copy_from_slice(message);
        let whom = if message[2] == FROM_HOST { FROM_HOST } else { EVERYONE };
        (copy[2], copy[3]) = (whom, FROM_HOST);
        self.enqueue_input(&copy[..message.len()]);
        assert!(self.queued <= QUEUE_BYTES, "within the queue");
        assert_eq!(copy[3], FROM_HOST, "from the host");
        Ok(())
    }

    /// Queues a whole input. A queue too full to take it drops it, as a flood would be.
    pub(crate) fn enqueue(&mut self, message: &[u8]) {
        let length = u32::try_from(message.len()).expect("a message");
        assert_eq!(original_game::size(message), Ok(length), "one whole input");
        let end = self.queued + length;
        if end > QUEUE_BYTES {
            return;
        }
        self.queue[crate::index(self.queued)..crate::index(end)].copy_from_slice(message);
        self.queued = end;
        assert!(self.queued <= QUEUE_BYTES, "within the queue");
    }

    /// Queues a person's input, or drops it when the queue is full but for the server's part:
    /// nobody has run it.
    pub(crate) fn enqueue_input(&mut self, message: &[u8]) {
        let length = u32::try_from(message.len()).expect("a message");
        assert!(length > 0, "an input");
        if self.queued + length <= QUEUE_BYTES - QUEUE_RESERVED_BYTES {
            self.enqueue(message);
        }
        assert!(self.queued <= QUEUE_BYTES, "within the queue");
    }

    /// Queues a lobby message for `route`.
    pub(crate) fn enqueue_lobby(&mut self, route: Route, message: &Lobby<'_>) {
        let mut bytes = [0u8; DATAGRAM_BYTES_MAX as usize];
        let length = lobby::encode(route, message, &mut bytes).expect("a lobby message fits");
        assert!(length <= INPUT_BYTES_MAX, "fits a tick alone");
        self.enqueue(&bytes[..crate::index(length)]);
    }

    /// Queues an engine message a tick carries (0x23, 0x2b, 0x2d) for `route`.
    pub(crate) fn enqueue_engine(&mut self, route: Route, message: &Engine<'_>) {
        let mut bytes = [0u8; DATAGRAM_BYTES_MAX as usize];
        let length = engine::encode(route, message, &mut bytes).expect("a short message");
        assert!(length >= engine::HEADER_BYTES, "a header");
        self.enqueue(&bytes[..crate::index(length)]);
    }
}

/// Joining (`EEHost::HandleClientConnectionRequest` 004c26ff, WON mode).
impl<'a> Server<'a> {
    /// A connection request: refused with the original's result in its order (a version or
    /// content mismatch, a game started, no human block of that name or no free slot), else
    /// seated and sent the join.
    fn admit(
        &mut self,
        peer: u32,
        request: &original_join::Request<'_>,
        firewalled: bool,
        address: &[u8],
        heard: &mut Heard,
        out: &mut Outbox,
    ) {
        let free = (1..=CLIENT_SLOTS).find(|s| self.clients[usize::from(*s)].is_none());
        let block = self.block_named(request.player);
        let result = if request.version != self.config.version {
            WRONG_VERSION
        } else if request.content != self.config.content {
            DIFFERENT_DATA
        } else if self.phase != Phase::Joining {
            ALREADY_STARTED
        } else if block.is_none() || free.is_none() {
            NO_ROOM
        } else {
            original_join::ACCEPTED
        };
        if result != original_join::ACCEPTED {
            self.refuse(peer, result, request.version, out);
            heard.refused = Some((peer, result));
            return;
        }
        let (slot, block) = (free.expect("checked"), block.expect("checked"));
        let mut client = Client {
            peer,
            block,
            name: [0; NAME_BYTES_MAX as usize],
            name_length: 0,
            version: [0; VERSION_BYTES_MAX as usize],
            version_length: 0,
            address: [0; NAME_BYTES_MAX as usize],
            address_length: 0,
            firewalled,
            player: 0,
            on_screen: false,
            completing: None,
            answering: false,
            lacking: 0,
        };
        client.name_length = copy_text(&mut client.name, request.player);
        client.version_length = copy_text(&mut client.version, request.version);
        client.address_length = copy_text(&mut client.address, address);
        self.clients[usize::from(slot)] = Some(client);
        self.lag.responses[usize::from(slot)] = Responses::default();
        self.respond(slot, 1, out);
        self.queue_join(slot);
        heard.joined = Some((peer, slot, block));
        assert!(self.slot_of(peer) == Some(slot), "seated");
        assert!(self.human_block(block), "a person's block");
    }

    /// Marks the client in `slot` as one that cannot host, as the original marks one behind a
    /// firewall: the 0x6a says so to everyone, and an election passes it over while another
    /// could host. False when it comes too late, the 0x6a sent, or for nobody. **[port]**
    pub fn pass_over(&mut self, slot: u8) -> bool {
        let early = self.phase < Phase::MainScreen;
        let client = self.clients.get_mut(usize::from(slot)).and_then(Option::as_mut);
        let Some(client) = client.filter(|_| early) else { return false };
        client.firewalled = true;
        assert!(slot != 0, "never the host");
        assert!(self.reconnects.is_none(), "a game not yet begun");
        true
    }

    /// The human block named `name` (ASCII case ignored) that no client holds yet: the room
    /// put every joiner in a block by its name (0067d57f), and the request finds it (004c26ff,
    /// WON mode).
    fn block_named(&self, name: &[u8]) -> Option<u8> {
        let held = |block: u8| self.clients.iter().flatten().any(|c| c.block == block);
        let found = (1..BLOCKS).find(|b| {
            self.human_block(*b)
                && !held(*b)
                && self.blocks[usize::from(*b)].name.eq_ignore_ascii_case(name)
        });
        assert!(found.is_none_or(|b| b != 0), "block 0 is the host's");
        found
    }

    /// A refusal: the 0x23 to the peer alone, from the host.
    fn refuse(&self, peer: u32, result: i32, version: &[u8], out: &mut Outbox) {
        let version = &version[..version.len().min(crate::index(VERSION_BYTES_MAX))];
        let response = Engine::ConnectionResponse {
            result,
            unread: 0,
            slot: original_join::NO_SLOT,
            tick: self.next_number,
            version,
        };
        let route = Route { for_slot: EVERYONE, from_slot: FROM_HOST };
        let mut bytes = [0u8; DATAGRAM_BYTES_MAX as usize];
        let length = engine::encode(route, &response, &mut bytes).expect("a short response");
        out.push(To::Peer(peer), &bytes[..crate::index(length)]);
        assert!(result != original_join::ACCEPTED, "a refusal");
    }

    /// The answer that seated slot `slot`, again: a migrated host's 0x38, else the 0x23.
    pub(crate) fn welcome(&self, slot: u8, out: &mut Outbox) {
        if self.reconnects.is_none() {
            self.respond(slot, original_join::ACCEPTED, out);
            return;
        }
        let tick = self.first_tick_of(slot);
        let welcome = Engine::ReconnectionResponse { result: 0, slot, tick };
        let mut bytes = [0u8; 16];
        let route = Route { for_slot: EVERYONE, from_slot: FROM_HOST };
        let length = engine::encode(route, &welcome, &mut bytes).expect("13 bytes");
        out.push(To::Slots(1 << slot), &bytes[..crate::index(length)]);
        assert!(slot >= 1, "a client's slot");
        assert_eq!(length, 13, "a header, the result, the slot and the tick");
    }

    /// The first tick slot `slot` is to take: the one it still owes an acknowledgement, which
    /// will be resent to it, else the next. The client drops every tick below the number its
    /// answer names, so naming a later one than it owes would hold the host back for good.
    pub(crate) fn first_tick_of(&self, slot: u8) -> u32 {
        let owed = self.sent.as_ref().filter(|sent| sent.missing() & (1 << slot) != 0);
        let first = owed.map_or(self.next_number, |sent| sent.number);
        assert!(first <= self.next_number, "sent already or the next");
        assert!((1..=CLIENT_SLOTS).contains(&slot), "a client's slot");
        first
    }

    /// The 0x23 that admits slot `slot` (result 1) or completes its join (result 0): its
    /// block, its slot, the next tick, and its own version echoed.
    fn respond(&self, slot: u8, result: i32, out: &mut Outbox) {
        let Some(client) = self.clients[usize::from(slot)] else { return };
        let response = Engine::ConnectionResponse {
            result,
            unread: client.block,
            slot,
            tick: self.first_tick_of(slot),
            version: &client.version[..usize::from(client.version_length)],
        };
        let route = Route { for_slot: EVERYONE, from_slot: FROM_HOST };
        let mut bytes = [0u8; DATAGRAM_BYTES_MAX as usize];
        let length = engine::encode(route, &response, &mut bytes).expect("a short response");
        out.push(To::Slots(1 << slot), &bytes[..crate::index(length)]);
        assert!(slot >= 1, "a client's slot");
    }

    /// Block `index` as the joiner `slot` receives it: its own block marked ready (`+0x35`,
    /// set for the joining player in WON mode, 004c26ff).
    fn block_for(&self, index: u8, joiner: u8) -> PlayerInformation<'a> {
        let mut block = self.blocks[usize::from(index)];
        let own = self.clients[usize::from(joiner)].is_some_and(|c| c.block == index);
        if own {
            block.ready = 1;
        }
        (block.index, block.local) = (u32::from(index), 0);
        assert!(index < BLOCKS, "one of sixteen");
        block
    }

    /// The join's inputs: the options and the sixteen blocks for the joiner, its block for
    /// every occupied slot, and the 0x23 with result 0 that completes it.
    fn queue_join(&mut self, slot: u8) {
        let to_joiner = Route { for_slot: slot, from_slot: FROM_HOST };
        self.enqueue_lobby(to_joiner, &Lobby::GameOptions(self.config.options));
        for index in 0..BLOCKS {
            let block = Lobby::PlayerInformation(self.block_for(index, slot));
            self.enqueue_lobby(to_joiner, &block);
        }
        let own = self.clients[usize::from(slot)].expect("seated").block;
        for other in 1..=CLIENT_SLOTS {
            if self.clients[usize::from(other)].is_some() {
                let route = Route { for_slot: other, from_slot: FROM_HOST };
                let block = Lobby::PlayerInformation(self.block_for(own, slot));
                self.enqueue_lobby(route, &block);
            }
        }
        let client = self.clients[usize::from(slot)].expect("seated");
        let complete = Engine::ConnectionResponse {
            result: 0,
            unread: client.block,
            slot,
            tick: self.next_number,
            version: &client.version[..usize::from(client.version_length)],
        };
        self.enqueue_engine(to_joiner, &complete);
        if let Some(client) = self.clients[usize::from(slot)].as_mut() {
            // The tick it rides in is set when it is packed ([`Server::send_tick`]).
            client.completing = Some(u32::MAX);
        }
        assert!(self.queued > 0, "the join waits for ticks");
    }

    /// A client's 0x2a: the half round trip graded and sent to everyone as its block's ping
    /// statistic (0x7a, `SendPingStat` 004c4c7c, for a human block only).
    fn ping_answered(&mut self, slot: u8, time: u32) {
        let Some(client) = self.clients[usize::from(slot)] else { return };
        let half = migration::half_round_trip(time, self.clock_ms);
        let stat =
            migration::PingStat { block: client.block, quality: migration::ping_quality(half) };
        let mut bytes = stat.encode();
        bytes[2] = EVERYONE;
        if self.human_block(client.block) {
            self.enqueue(&bytes);
        }
        assert!(slot >= 1, "a client's slot");
    }
}

/// The start: loading, the slots, the game screen and the start of the game.
impl Server<'_> {
    /// Starts loading (`StartLoadingGame_0067e1d6`): the 0x5d with the human blocks' count
    /// and the seed, for everyone. The host then loads too and calls [`Server::loaded`].
    pub fn start_loading(&mut self) {
        assert_eq!(self.phase, Phase::Joining, "once");
        let humans = (0..BLOCKS).filter(|b| self.human_block(*b)).count();
        let humans = u8::try_from(humans).expect("sixteen blocks");
        self.players = humans.max(1);
        self.more_than_one = humans > 1;
        let start = Lobby::StartLoading { players: humans, seed: self.config.seed };
        self.enqueue_lobby(Route { for_slot: EVERYONE, from_slot: FROM_HOST }, &start);
        self.phase = Phase::Loading;
        assert!(self.players >= 1, "the host plays");
        assert_eq!(self.phase, Phase::Loading, "loading");
    }

    /// How far the host's own loading is (`AdvanceLoadingProgress_006620a1`): a 0x94 for
    /// everyone, from its row of the loading screen.
    pub fn load_percent(&mut self, row: u8, percent: u8) {
        assert!(row < BLOCKS, "a row a block");
        assert!(percent <= 100, "a percent");
        let (first, percent) = (u32::from(row), u32::from(percent));
        self.percents.note(first, percent);
        let route = Route { for_slot: EVERYONE, from_slot: FROM_HOST };
        self.enqueue_lobby(route, &Lobby::LoadPercent { first, percent });
    }

    /// Everyone's progress loading, by the loading screen's rows.
    pub fn percents(&self) -> &lobby::Percents {
        &self.percents
    }

    /// The host's world is built with `count` players, nature's included (`DAT_009183cc`),
    /// which a vote's closing counts up to (`StartVote` 004c4503): a scenario may hold a player
    /// for each of the sixteen blocks, with nature seventeen.
    pub fn set_world_players(&mut self, count: u8) {
        assert!(count >= 1, "nature at least");
        assert!(count <= BLOCKS + 1, "a player a block, and nature");
        self.world_players = count;
    }

    /// The host loaded as world player `player`.
    pub fn loaded(&mut self, player: u8, heard: &mut Heard) {
        assert!(player >= 1, "player 0 is nature");
        assert_eq!(self.phase, Phase::Loading, "while loading");
        self.own_player = player;
        self.after_load(heard);
        assert!(self.own_player != 0, "loaded");
    }

    fn client_loaded(&mut self, slot: u8, player: u8, heard: &mut Heard) {
        let Some(client) = self.clients[usize::from(slot)].as_mut() else { return };
        // A player no world has is no answer: it would index past every player table.
        if self.phase != Phase::Loading || player == 0 || player >= WORLD_PLAYERS {
            return;
        }
        client.player = player;
        heard.loaded = Some((slot, player));
        self.after_load(heard);
        assert!(self.player_of(slot) == Some(player), "kept");
    }

    /// When every person has loaded: a 0x6a for every human world player in order
    /// (`EEServer::SendPlayerSlotInfos_004c483a`: the host's at 0xfe with its address, a
    /// client's at its slot), then the game screen (0x97).
    pub(crate) fn after_load(&mut self, heard: &mut Heard) {
        let clients_in = self.clients.iter().flatten().all(|c| c.player != 0);
        if self.own_player == 0 || !clients_in || self.phase != Phase::Loading {
            return;
        }
        // 004c483a sends the slots only while more than one of those who were to load is
        // still there: the people counted at the start (`+0x2c`) less those removed while
        // loading (`+0x337`, counted by `EEServer::RemovePlayer_004c2ff7`), so the host
        // alone, with every client gone, sends none, the game screen all the same.
        if self.clients.iter().flatten().count() >= 1 {
            self.send_player_slots();
        }
        let everyone = Route { for_slot: EVERYONE, from_slot: FROM_HOST };
        self.enqueue_lobby(everyone, &Lobby::LoadMainScreen { mode: 0 });
        self.phase = Phase::MainScreen;
        self.after_screen(heard);
        assert!(self.phase >= Phase::MainScreen, "on to the game screen");
    }

    /// The 0x6a of 004c483a for every human world player from 1, to everyone. The original finds a
    /// player's connection by its name among the lobby's blocks, which no two people share; here
    /// each client's own report says which player it loaded as. For a person lost while loading
    /// the original sends slot 0xff with no address, which leaves every receiver as it was, since
    /// a player starts with slot 0xff (`RTSPlayer::Reset` 0055fb2c) and leaves at the 0x2d all the
    /// same. Only on a random map does world player 1 start with 0xfe, the host's, on every peer
    /// (005267f8): it is the host there, which is never the one lost. The port sends none
    /// **[port]**.
    fn send_player_slots(&mut self) {
        let everyone = Route { for_slot: EVERYONE, from_slot: FROM_HOST };
        assert!(self.own_player != 0, "the host loaded");
        for player in 1..WORLD_PLAYERS {
            let mut address = [0u8; NAME_BYTES_MAX as usize];
            let (slot, flag, length) = if player == self.own_player {
                let length = copy_text(&mut address, self.config.host_address);
                (FROM_HOST, 0, length)
            } else if let Some((slot, client)) = self.client_playing(player) {
                let length = copy_text(&mut address, client.address());
                (slot, u8::from(client.firewalled), length)
            } else {
                continue;
            };
            let address = &address[..usize::from(length)];
            let message = Lobby::PlayerSlot { index: player, slot, flag, address };
            self.enqueue_lobby(everyone, &message);
            self.seat(player, slot, flag != 0);
        }
        assert!(self.seats[usize::from(self.own_player)].human, "the host seated");
    }

    fn client_playing(&self, player: u8) -> Option<(u8, Client)> {
        let at = self.clients.iter().position(|c| c.is_some_and(|c| c.player == player))?;
        let slot = u8::try_from(at).expect("sixteen entries");
        assert!(player != 0, "a world player");
        Some((slot, self.clients[at].expect("found")))
    }

    /// The lobby's name for the person who plays world player `player`.
    pub fn name_of(&self, player: u8) -> Option<&[u8]> {
        let own = player != 0 && player == self.own_player;
        let at = if own { 0 } else { self.client_playing(player)?.1.block };
        let block = self.blocks.get(usize::from(at))?;
        assert!(player != 0, "a world player");
        assert!(u32::from(at) < u32::from(BLOCKS), "one of the blocks");
        Some(block.name)
    }

    /// Keeps world player `player`'s seat for a later election.
    pub(crate) fn seat(&mut self, player: u8, slot: u8, firewalled: bool) {
        let at = usize::from(player);
        assert!(at < self.seats.len(), "a world player");
        self.seats[at] = Seat { human: true, slot, firewalled, out: false };
        assert!(self.seats[at].human, "seated");
    }

    fn client_on_screen(&mut self, slot: u8, heard: &mut Heard) {
        let Some(client) = self.clients[usize::from(slot)].as_mut() else { return };
        client.on_screen = true;
        self.after_screen(heard);
        assert!(slot >= 1, "a client's slot");
    }

    /// When every client is on the game screen (004b844a): the start of the game (0x2d, the
    /// host's clock) for everyone.
    pub(crate) fn after_screen(&mut self, heard: &mut Heard) {
        if self.phase != Phase::MainScreen || !self.clients.iter().flatten().all(|c| c.on_screen) {
            return;
        }
        let start = Engine::StartGame { value: self.clock_ms };
        self.enqueue_engine(Route { for_slot: EVERYONE, from_slot: FROM_HOST }, &start);
        self.phase = Phase::Starting;
        heard.starting = true;
        assert!(self.queued > 0, "the start waits for a tick");
    }
}

/// Copies text into a name-sized buffer, cut to fit.
pub(crate) fn copy_text<const N: usize>(target: &mut [u8; N], text: &[u8]) -> u8 {
    let kept = text.len().min(N).min(255);
    target[..kept].copy_from_slice(&text[..kept]);
    assert!(kept <= N, "bounded");
    u8::try_from(kept).expect("at most 255")
}
