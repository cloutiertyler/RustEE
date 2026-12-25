//! The port as a client of an original host: the game side of joining a game that NeoEE or the
//! base game hosts, as `NESynchronousClient` and `EEClient` play it (`notes/network_messages.md`
//! 6, `notes/network_transport.md` 6, `notes/neoee_join.md`). [`Guest`] is a state machine
//! with
//! no I/O: datagrams arrive opened and leave unsealed through an [`Outbox`]; time passes as an
//! argument.
//!
//! - **The join.** The connection request (0x22) goes at once, again after 10 s and then every
//!   5 s ([`crate::original_join::Joining`]). A 0x23 with result 1 gives the network slot, the
//!   lobby block and the tick the client starts at; any other result refuses it.
//! - **Ticks.** A tick numbered at or below the last accepted is not run again; its 0x27 is
//!   sent again. A pre-game tick (PT count 0xff) counts at once and its inputs for everyone or
//!   for this client run as they arrive: 0xa9 and the 0x5b blocks are kept, 0x23 result 0
//!   completes the join, 0x5d asks the caller to load, 0x6a names a player's slot, 0x97 answers
//!   0x98 at once and 0x2d starts the game. A game tick is answered at once with the counter
//!   before it counts (its physics has not run it yet) and handed to the caller with its inputs.
//! - **Answers.** 0x29 is echoed as 0x2a; the caller sends 0x5e when loaded
//!   ([`Guest::loaded`]), 0x32 when a tick asks for a checksum ([`Guest::checksummed`]), its
//!   own game messages ([`Guest::input`]) and 0x24 to leave ([`Guest::leave`]).
//! - **Other NeoEE players are marked as unable to host** under a NeoEE host
//!   (`Guest::mark_originals`) **[port]**.
//! - **NeoEE's 0x71.** A client claiming NeoEE ([`Config::neoee`]) sends `LoadUnitData` (0x71:
//!   `u32` 0x92, `u8` 1) as the 0x97 enters the game screen, before its 0x98, as NeoEE's client
//!   did in every capture; base 1.13's client sends none (`live-13.log`). Its `Execute`
//!   (004b8e06, read from the binary: the export has no body for it) only sets the sender's
//!   unit-hack data (`player+0xa2c`, `FUN_0055bbe0`) and posts the interface's thread messages
//!   0x409 and 0x404, so it changes nothing the checksum reads: every instruction that reads
//!   `+0xa2c` in the binary is a 0x6b's `HackANewUnit` (004b70cc), this `Execute` and
//!   `EEWorld::Shutdown` (0052d791).
//! - **The engine's answers** (`NESynchronousClient::ProcessMessage` lle:10052b68): a pause
//!   (0x33) is answered 0x34 and an unpause (0x35) 0x36, each with the host's id, from this
//!   client's slot; the disconnection response (0x25) ends a leave; 0x3a only keeps the link
//!   alive; a reconnection response (0x38) after a migration adopts its slot (when not 0xff)
//!   and its tick, as a 0x23 does ([`Guest::reconnect`]).
//! - **Seats.** Each 0x6a (world player, network slot, firewall flag, address) is kept: the
//!   election after a host drops reads them ([`Guest::elect`]), and the migration's slot infos
//!   (0x7c) inside game ticks update them (`original_migration`).
//!
//! Every answer's bytes were checked against what a NeoEE client sent to the port's host
//! (`game/parity/neoee-5.log`, `neoee-10.log`): the counters, the empty `u16` and the order of
//! 0x71 and 0x98 before the tick's 0x27.

use crate::original_engine::{self as engine, EVERYONE, Engine, FROM_HOST, Route};
use crate::original_game;
use crate::original_host::{DATAGRAM_BYTES_MAX, PRE_GAME};
use crate::original_join::{self as join, Joining, Step};
use crate::original_kick::Answer;
use crate::original_lobby::{self as lobby, GameOptions, Lobby, PlayerInformation};
use crate::original_lobby_change as change;
use crate::original_migration::{self as migration, Outcome, Seat};

/// Lobby blocks the host sends (0x5b, indices 0 to 15).
pub const BLOCKS: u32 = lobby::BLOCKS as u32;
/// World players, nature (0) included: the seats the 0x6a's and 0x7c's index.
pub const PLAYERS: u32 = 17;
/// The longest peer address a 0x6a's text is kept to.
pub const ADDRESS_BYTES_MAX: u32 = 64;
/// Datagrams one call writes at most: the checks echoed, 0x71, a 0x6a for each other NeoEE
/// guest, 0x98 and the tick's 0x27, with room to spare.
pub const OUTBOX_DATAGRAMS: u32 = 24;
/// The most connection checks one tick's are echoed: the original's host packs one, and a tick
/// from the network may hold more than the outbox has room for beside its other answers.
const CHECKS_ECHOED_MAX: u32 = 4;
const _: () = assert!(CHECKS_ECHOED_MAX + (PLAYERS - 1) + 3 <= OUTBOX_DATAGRAMS);
/// NeoEE's `LoadUnitData` (0x71) on entering the game: the unit data and the flag.
pub const LOAD_UNIT_DATA: u8 = 0x71;
pub const NEOEE_UNIT_DATA: u32 = 0x92;
pub const NEOEE_UNIT_FLAG: u8 = 1;
/// The engine messages answered here without the engine's decoder (`notes/network_transport.md`
/// 6: 0x25 `u32`; 0x33 and 0x35 `u32` id and a `u32`; 0x34 and 0x36 `u32` id).
pub const DISCONNECTION_RESPONSE: u8 = 0x25;
pub const PAUSE: u8 = 0x33;
pub const PAUSE_RESPONSE: u8 = 0x34;
pub const UNPAUSE: u8 = 0x35;
pub const UNPAUSE_RESPONSE: u8 = 0x36;
/// A client's request to pause or go on (`NEMClientRequestPause`, a bare header).
pub const REQUEST_PAUSE: u8 = 0x39;
const PAUSE_BYTES: u32 = engine::HEADER_BYTES + 8;
const PAUSE_RESPONSE_BYTES: u32 = engine::HEADER_BYTES + 4;

const _: () = assert!(PLAYERS == crate::original_orders::SLOTS);
const _: () = assert!(ADDRESS_BYTES_MAX <= engine::TEXT_BYTES_MAX);

/// Datagrams to send, unsealed, in order: the guest's own, as `original_host`'s holds two.
#[derive(Clone, Debug)]
pub struct Outbox {
    pub datagrams: [[u8; DATAGRAM_BYTES_MAX as usize]; OUTBOX_DATAGRAMS as usize],
    pub lengths: [u32; OUTBOX_DATAGRAMS as usize],
    pub count: u32,
}

impl Default for Outbox {
    fn default() -> Outbox {
        Outbox {
            datagrams: [[0; DATAGRAM_BYTES_MAX as usize]; OUTBOX_DATAGRAMS as usize],
            lengths: [0; OUTBOX_DATAGRAMS as usize],
            count: 0,
        }
    }
}

impl Outbox {
    /// The datagrams written, in order.
    pub fn iter(&self) -> impl Iterator<Item = &[u8]> {
        assert!(self.count <= OUTBOX_DATAGRAMS, "within the outbox");
        assert!(self.lengths.iter().all(|l| *l <= DATAGRAM_BYTES_MAX), "each fits");
        let count = crate::index(self.count);
        self.datagrams[..count].iter().zip(&self.lengths).map(|(d, l)| &d[..crate::index(*l)])
    }

    /// Whether another datagram fits.
    pub fn room(&self) -> bool {
        assert!(self.count <= OUTBOX_DATAGRAMS, "within the outbox");
        self.count < OUTBOX_DATAGRAMS
    }

    fn next(&mut self) -> &mut [u8] {
        assert!(self.count < OUTBOX_DATAGRAMS, "a call writes at most so many");
        let at = crate::index(self.count);
        assert_eq!(self.lengths[at], 0, "an unused entry");
        &mut self.datagrams[at]
    }

    fn commit(&mut self, length: u32) {
        assert!(length >= engine::HEADER_BYTES, "a datagram holds a header");
        assert!(length <= DATAGRAM_BYTES_MAX, "within a datagram");
        self.lengths[crate::index(self.count)] = length;
        self.count += 1;
    }

    fn push(&mut self, bytes: &[u8]) {
        let length = u32::try_from(bytes.len()).expect("a datagram");
        assert!(length <= DATAGRAM_BYTES_MAX, "within a datagram");
        self.next()[..bytes.len()].copy_from_slice(bytes);
        self.commit(length);
    }
}

/// A world player's seat as the 0x6a's named it, with the peer's address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Address {
    bytes: [u8; ADDRESS_BYTES_MAX as usize],
    length: u8,
}

/// The percentages NeoEE says while it loads a random map (0x94), as host and as client, in all
/// 135 whole loadings recorded. The port says each fifth once at most, so never 60 twice. What it
/// says loading a file is **[gap]**: such a peer is not taken for NeoEE.
const NEOEE_LOADING: [u32; 6] = [21, 42, 60, 60, 80, 100];
/// A slot that said something else.
const NOT_NEOEE: u8 = 0xff;
/// The network slots whose loading is kept: the clients' and, last, the host's.
const NEOEE_SLOTS: u8 = 17;

/// Where network slot `slot`'s loading is kept.
fn neoee_slot(slot: u8) -> Option<usize> {
    let at = if slot == FROM_HOST { NEOEE_SLOTS - 1 } else { slot };
    let kept = slot == FROM_HOST || slot < NEOEE_SLOTS - 1;
    assert!(!kept || at < NEOEE_SLOTS, "one of them");
    kept.then_some(usize::from(at))
}

const NOBODY: Seat = Seat { human: false, slot: lobby::NO_SLOT, firewalled: false, out: false };
/// The longest 0xa9 and 0x5b kept: their fixed fields and the longest string.
const OPTIONS_BYTES_MAX: u32 = 5 + 48 + 4 + engine::TEXT_BYTES_MAX + 2;
const BLOCK_BYTES_MAX: u32 = 5 + 37 + 4 + engine::TEXT_BYTES_MAX + 2;
/// A bare 0x27: header, two words, the `u16` and the count.
const RESPONSE_BYTES: u32 = 15;
/// The longest player name the request carries.
pub const NAME_BYTES_MAX: u32 = 64;

const _: () = assert!(OPTIONS_BYTES_MAX < engine::CLIENT_RECEIVE_BYTES_MAX, "fits a datagram");
const _: () = assert!(BLOCK_BYTES_MAX < OPTIONS_BYTES_MAX, "a block is shorter");

/// Who the client is and what it claims: the name, the version string and content checksum
/// the host compares (`original_join::admit`), and how many requests it sends before giving up.
#[derive(Clone, Copy, Debug)]
pub struct Config<'a> {
    pub name: &'a [u8],
    pub version: &'a [u8],
    pub content: u32,
    pub behind_firewall: bool,
    pub attempts: u32,
    /// Answer as NeoEE's client: its 0x71 on entering the game.
    pub neoee: bool,
}

/// A game tick for the caller to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tick<'d> {
    /// The client's counter before this tick: what its 0x32 carries.
    pub number: u32,
    /// Physics ticks to run after the inputs.
    pub ticks: u8,
    /// Physics ticks per second (`RTSPhysics::SetRate`).
    pub rate: u8,
    /// Send a checksum of the state before the inputs ([`Guest::checksummed`]).
    pub checksum: bool,
    pub dump: bool,
    /// The tick's game messages, back to back, and their count.
    pub count: u8,
    pub inputs: &'d [u8],
}

impl<'d> Tick<'d> {
    /// The tick as the executor runs it (`original_feed::Feed::run`).
    pub fn turn(&self) -> crate::original_feed::Turn<'d> {
        assert!(self.ticks != PRE_GAME, "a game tick");
        assert!(self.count > 0 || self.inputs.is_empty(), "inputs or none");
        crate::original_feed::Turn {
            rate: self.rate,
            grant: self.ticks,
            checksum: self.checksum,
            dump: self.dump,
            count: self.count,
            inputs: self.inputs,
        }
    }
}

/// What one datagram asked of the caller.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heard<'d> {
    /// Admitted (0x23, result 1): the network slot and the lobby block.
    pub joined: Option<(u8, u8)>,
    /// Refused (0x23, another result).
    pub refused: Option<i32>,
    /// Told to go after admission (a 0x23 on its own: removed, booted, the host gone, or the
    /// game in progress, `original_kick::answer`): the result. The client disconnects.
    pub dropped: Option<i32>,
    /// The join is complete (0x23 result 0 in a tick): the options and blocks are in.
    pub complete: bool,
    /// Load the game: the human players and the seed (0x5d).
    pub load: Option<(u8, u32)>,
    /// A player's network slot (0x6a): the world player and its slot (0xfe the host).
    pub player_slot: Option<(u8, u8)>,
    /// The game screen was entered (0x97); 0x98 went out.
    pub main_screen: bool,
    /// The game started (0x2d): make the start's one draw.
    pub start: bool,
    /// Run a game tick.
    pub tick: Option<Tick<'d>>,
    /// A player was removed (0x2b): its world player (0xfe the host), whether it was out of
    /// sync, and whether it was leaving anyway (exiting, which silences the removal,
    /// `EEClient::OnPlayerDropped` 004b02fc).
    pub removed: Removals,
    /// The host paused (true, 0x33) or unpaused (false, 0x35); the answer went out.
    pub paused: Option<bool>,
    /// The host answered this client's leave (0x25).
    pub left: bool,
    /// The new host took this client back (0x38): its slot and the host's tick.
    pub reconnected: Option<(u8, u32)>,
    /// Migration slot infos (0x7c) this tick applied to the seats.
    pub slot_infos: u8,
    /// Who lags (0xa8, on its own): the world players, a bit each from player 1, and whether
    /// the host resent them a tick (`EEMLagStatus::Execute` 004b805e).
    pub lag: Option<(u16, bool)>,
    /// The host's save request (0x64, `crate::original_save`), which comes on its own before
    /// the tick that grants nothing (`SendCommunicationsTick` sends the waited message first):
    /// save between the ticks, then answer with [`Guest::saved`].
    pub save_request: Option<&'d [u8]>,
}

/// The players one datagram removed (0x2b), in order: two people booted in one period are
/// removed in one tick, so one alone would miss a client's own removal, or the host's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Removals {
    list: [(u8, bool, bool); PLAYERS as usize],
    count: u8,
}

impl Removals {
    fn push(&mut self, removal: (u8, bool, bool)) {
        if let Some(entry) = self.list.get_mut(usize::from(self.count)) {
            *entry = removal;
            self.count += 1;
        }
        assert!(u32::from(self.count) <= PLAYERS, "a world's players at most");
    }

    /// Each removed world player (0xfe the host), whether it was out of sync, and whether it
    /// was leaving anyway.
    pub fn iter(&self) -> impl Iterator<Item = (u8, bool, bool)> + '_ {
        assert!(u32::from(self.count) <= PLAYERS, "a world's players at most");
        self.list[..usize::from(self.count)].iter().copied()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Message(engine::Error),
    Inputs(original_game::Error),
    /// A save request that does not read.
    Save(crate::original_save::Error),
}

/// The port's client of an original host.
#[derive(Clone, Debug)]
pub struct Guest<'a> {
    config: Config<'a>,
    joining: Joining,
    slot: u8,
    block: u8,
    /// The lowest tick number still to be accepted.
    next: u32,
    /// Ticks counted (`NumberOfCTsProcessedInPhysics`), pre-game ones included.
    counted: u32,
    response: [u8; RESPONSE_BYTES as usize],
    response_length: u32,
    /// How many ticks this client's count lacks of a new host's, which counted on through the
    /// ones it sent before this client was back ([`Guest::checksummed`]).
    lacking: u32,
    options: [u8; OPTIONS_BYTES_MAX as usize],
    options_length: u32,
    blocks: [[u8; BLOCK_BYTES_MAX as usize]; BLOCKS as usize],
    block_lengths: [u32; BLOCKS as usize],
    started: bool,
    /// Whether a tick has granted a physics tick yet ([`Guest::granted`]).
    granted: bool,
    /// Every world player's seat, from the 0x6a's and the 0x7c's.
    seats: [Seat; PLAYERS as usize],
    addresses: [Address; PLAYERS as usize],
    /// The world player a 0x6a named at this client's slot.
    own_player: Option<u8>,
    paused: bool,
    /// The last pause or unpause applied: its id, and which it was.
    pause_heard: Option<(u32, bool)>,
    leaving: bool,
    reconnecting: bool,
    /// Whether the host's last tick carried its own removal ([`removes_host`]): nothing more of
    /// its is taken, and that tick stays unanswered, until a new host is found.
    host_out: bool,
    /// The world player this client said it loaded as (0x5e), the milliseconds since it last
    /// said so, and whether the host has moved on to the game screen (0x97).
    loaded_as: Option<u8>,
    loaded_wait_ms: u32,
    main_screen: bool,
    /// Everyone's progress loading (0x94), this client's own come back from the host included.
    percents: lobby::Percents,
    /// How much of NeoEE's loading each network slot has shown, the host's last
    /// ([`Guest::note_neoee`]).
    neoee_loading: [u8; NEOEE_SLOTS as usize],
}

/// How often a client that has loaded says so again until the host's 0x97 arrives. A port-only
/// addition: the original sends its 0x5e once, as a plain datagram
/// (`SetUpGameFromFile_004ceb70` hands it to `EEClient` slot 6, which is
/// `NESynchronousClient::ProcessLocalUserInput`, not the guaranteed slot 5 that would put it in
/// a 0x27), so a lost one leaves the host waiting. The original's host counts each sender once
/// (004beffb looks the slot up with `FUN_004c11f8` before counting), so the repeats change
/// nothing on an original host, and the port's hosts ignore them the same way.
pub const LOADED_RESEND_MS: u32 = 1000;

impl<'a> Guest<'a> {
    /// A client that has sent nothing yet. The name and version must fit the request.
    pub fn new(config: Config<'a>) -> Guest<'a> {
        assert!(config.name.len() <= crate::index(NAME_BYTES_MAX), "a short name");
        assert!(config.version.len() <= crate::index(engine::TEXT_BYTES_MAX), "a short version");
        assert!(config.attempts >= 1, "at least one request");
        Guest {
            config,
            joining: Joining::start(),
            slot: lobby::NO_SLOT,
            block: lobby::NO_SLOT,
            next: 0,
            counted: 0,
            response: [0; RESPONSE_BYTES as usize],
            response_length: 0,
            lacking: 0,
            options: [0; OPTIONS_BYTES_MAX as usize],
            options_length: 0,
            blocks: [[0; BLOCK_BYTES_MAX as usize]; BLOCKS as usize],
            block_lengths: [0; BLOCKS as usize],
            started: false,
            granted: false,
            seats: [NOBODY; PLAYERS as usize],
            addresses: [Address { bytes: [0; ADDRESS_BYTES_MAX as usize], length: 0 };
                PLAYERS as usize],
            own_player: None,
            paused: false,
            pause_heard: None,
            leaving: false,
            reconnecting: false,
            host_out: false,
            loaded_as: None,
            loaded_wait_ms: 0,
            main_screen: false,
            percents: lobby::Percents::default(),
            neoee_loading: [0; NEOEE_SLOTS as usize],
        }
    }

    /// Has a test's client speak as the port's in a NeoEE game, or as an original.
    #[cfg(test)]
    pub(crate) fn speak_neoee(&mut self, neoee: bool) {
        assert!(!self.started, "before the game");
        self.config.neoee = neoee;
        assert_eq!(self.config.neoee, neoee, "set");
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    /// The world player this client plays, once a 0x6a named its slot.
    pub fn own_player(&self) -> Option<u8> {
        assert!(self.own_player.is_none_or(|p| u32::from(p) < PLAYERS), "a world player");
        self.own_player
    }

    /// World player `player`'s seat as the 0x6a's and 0x7c's left it.
    pub fn seat_of(&self, player: u8) -> Option<Seat> {
        let seat = self.seats.get(usize::from(player)).copied()?;
        assert!(seat.human || seat.slot == lobby::NO_SLOT, "only people have slots");
        Some(seat)
    }

    /// The address a 0x6a gave for world player `player`'s peer.
    pub fn address(&self, player: u8) -> Option<&[u8]> {
        let address = self.addresses.get(usize::from(player))?;
        assert!(u32::from(address.length) <= ADDRESS_BYTES_MAX, "kept within its buffer");
        (address.length > 0).then(|| &address.bytes[..usize::from(address.length)])
    }

    /// The silence this client allows its host: NeoEE's when it claims NeoEE.
    pub fn silence(&self) -> crate::original_guest_migration::Silence {
        use crate::original_guest_migration::Silence;
        if self.config.neoee { Silence::neoee() } else { Silence::default() }
    }

    pub fn joining(&self) -> Joining {
        self.joining
    }

    /// The network slot and lobby block the host gave, once joined.
    pub fn seat(&self) -> Option<(u8, u8)> {
        let joined = matches!(self.joining, Joining::Joined { .. });
        assert_eq!(joined, self.slot != lobby::NO_SLOT, "a slot exactly when joined");
        joined.then_some((self.slot, self.block))
    }

    pub fn started(&self) -> bool {
        self.started
    }

    /// Whether the host has granted a physics tick yet: the client's count of them, `+0xbc`, which
    /// `HandleMessage` (004b065b) raises by each game tick's grant, is no longer 0. Until then a
    /// host lost cancels the game, and from then on one is elected (`HandleConnectionLost`
    /// 004b0b74), whenever the 0x2d came.
    pub fn granted(&self) -> bool {
        assert!(!self.granted || self.counted > 0, "granted by a tick that was counted");
        self.granted
    }

    /// Whether a host's answer to a connection or reconnection request is still to come.
    pub fn awaits_answer(&self) -> bool {
        let awaits = self.reconnecting || self.seat().is_none();
        assert!(awaits || self.slot != lobby::NO_SLOT, "answered with a slot");
        awaits
    }

    /// Ticks counted so far.
    pub fn counted(&self) -> u32 {
        self.counted
    }

    /// The game options the host sent (0xa9), once they arrived.
    pub fn options(&self) -> Option<GameOptions<'_>> {
        let bytes = &self.options[..crate::index(self.options_length)];
        let Ok((_, Lobby::GameOptions(options))) = lobby::decode(bytes) else { return None };
        assert!(self.options_length > 0, "kept bytes");
        Some(options)
    }

    /// Lobby block `index` as the host last sent it (0x5b).
    pub fn block(&self, index: u8) -> Option<PlayerInformation<'_>> {
        let at = usize::from(index);
        let length = *self.block_lengths.get(at)?;
        let Ok((_, Lobby::PlayerInformation(block))) =
            lobby::decode(&self.blocks[at][..crate::index(length)])
        else {
            return None;
        };
        assert!(length > 0, "kept bytes");
        assert_eq!(block.index, u32::from(index), "kept at its index");
        Some(block)
    }

    /// Lets `elapsed_ms` pass: sends the connection request when it is due.
    pub fn elapse(&mut self, elapsed_ms: u32, out: &mut Outbox) -> Step {
        let step = self.joining.elapse(elapsed_ms, self.config.attempts);
        if step == Step::Send {
            let request = Engine::ConnectionRequest {
                behind_firewall: self.config.behind_firewall,
                version: self.config.version,
                player: self.config.name,
                content: self.config.content,
            };
            let route = Route { for_slot: EVERYONE, from_slot: EVERYONE };
            let length = engine::encode(route, &request, out.next()).expect("a short request");
            out.commit(length);
            assert!(length > engine::HEADER_BYTES, "a body");
        }
        assert!(step != Step::Send || out.count >= 1, "a request written");
        self.repeat_loaded(elapsed_ms, out);
        step
    }

    /// Says the 0x5e again every [`LOADED_RESEND_MS`] until the host's 0x97 arrives, then the
    /// 0x98 until the game starts: a host waits for both without a limit. The original's host
    /// counts each sender of a 0x98 once too (004b844a looks it up before counting).
    fn repeat_loaded(&mut self, elapsed_ms: u32, out: &mut Outbox) {
        let Some(player) = self.loaded_as else { return };
        if self.started {
            return;
        }
        self.loaded_wait_ms = self.loaded_wait_ms.saturating_add(elapsed_ms);
        if self.loaded_wait_ms < LOADED_RESEND_MS {
            return;
        }
        self.loaded_wait_ms = 0;
        if self.main_screen {
            self.say_on_screen(out);
        } else {
            let response = Lobby::StartLoadingResponse { slot: self.slot, player, unread: 0 };
            self.send_lobby(&response, EVERYONE, out);
        }
        assert!(out.count >= 1, "said again");
        assert_eq!(self.loaded_wait_ms, 0, "the wait starts over");
    }

    /// Takes an opened datagram from the host.
    pub fn receive<'d>(
        &mut self,
        datagram: &'d [u8],
        out: &mut Outbox,
    ) -> Result<Heard<'d>, Error> {
        let mut heard = Heard::default();
        // The socket reads at most this much; a longer datagram is not one the client was sent.
        if datagram.len() > crate::index(engine::CLIENT_RECEIVE_BYTES_MAX) {
            return Err(Error::Message(engine::Error::Trailing));
        }
        let kind = *datagram.get(1).ok_or(Error::Message(engine::Error::Truncated))?;
        if matches!(kind, DISCONNECTION_RESPONSE | PAUSE | UNPAUSE) {
            self.engine_answer(kind, datagram, &mut heard, out)?;
            return Ok(heard);
        }
        if kind == crate::original_save::LOAD_OR_SAVE {
            if self.seat().is_some() && self.started {
                crate::original_save::read(datagram).map_err(Error::Save)?;
                heard.save_request = Some(datagram);
            }
            assert!(heard.save_request.is_none_or(|r| r.len() == datagram.len()), "whole");
            return Ok(heard);
        }
        if let Some(lag) = original_game::decode_lag_status(datagram).map_err(Error::Inputs)? {
            heard.lag = self.seat().is_some().then_some(lag);
            return Ok(heard);
        }
        let (_, message) = engine::decode(datagram).map_err(Error::Message)?;
        match message {
            Engine::ConnectionResponse { result, unread, slot, tick, .. } => {
                self.answer(result, unread, slot, tick, &mut heard);
            }
            Engine::ReconnectionResponse { slot, tick, .. } if self.reconnecting => {
                // As for a 0x23: a slot other than none becomes this client's, and the engine's
                // counter goes one below the host's tick (lle:10052b68).
                if slot != lobby::NO_SLOT {
                    self.slot = slot;
                }
                (self.next, self.reconnecting, self.response_length) = (tick, false, 0);
                self.lacking = tick.saturating_sub(self.counted);
                self.host_out = false;
                // The new host numbers its own pauses, and starts unpaused.
                (self.pause_heard, self.paused) = (None, false);
                heard.reconnected = Some((self.slot, tick));
            }
            Engine::Tick { number, ticks, unread, checksum, dump, count, messages } => {
                if self.seat().is_none() {
                    return Ok(heard);
                }
                if self.reconnecting || self.host_out {
                    return Ok(heard);
                }
                if number < self.next {
                    self.respond_again(number, out);
                    return Ok(heard);
                }
                self.next = number.wrapping_add(1);
                if ticks == PRE_GAME {
                    self.counted += 1;
                    self.run_inputs(messages, count, &mut heard, out)?;
                    heard.removed = removals_in(messages, count);
                    self.respond(number, out);
                } else {
                    heard.removed = removals_in(messages, count);
                    self.host_out = removes_host(&heard.removed);
                    if !self.host_out {
                        self.respond(number, out);
                    }
                    heard.slot_infos = self.apply_slot_infos(messages, count);
                    let tick = Tick {
                        number: self.counted,
                        ticks,
                        rate: unread,
                        checksum: checksum && !dump,
                        dump,
                        count,
                        inputs: messages,
                    };
                    heard.tick = Some(tick);
                    self.counted += 1;
                    self.granted |= ticks > 0;
                }
            }
            Engine::ConnectionCheck { time } if self.seat().is_some() => {
                self.send(&Engine::ConnectionCheckResponse { time }, FROM_HOST, out);
            }
            Engine::RemovePlayer { slot, out_of_sync, exiting, .. } => {
                heard.removed.push((slot, out_of_sync, exiting));
            }
            _ => {}
        }
        self.unseat(&heard.removed);
        assert!(out.count <= OUTBOX_DATAGRAMS, "within the outbox");
        assert!(heard.joined.is_none() || self.slot != lobby::NO_SLOT, "admitted into a slot");
        Ok(heard)
    }

    /// Takes the slots of the players a datagram removed, as the original's client does on the
    /// 0x2b (`OnPlayerDropped` 004b02fc: `PlayerLeft` 00530bf8 sets `+0x464` to 0xff), so that no
    /// later election (0040529a) chooses one who left or waits for them. The host's own slot is
    /// the election's to take, and this client's stays: its removal ends its game.
    fn unseat(&mut self, removed: &Removals) {
        for (player, ..) in removed.iter() {
            if Some(player) == self.own_player {
                continue;
            }
            if let Some(seat) = self.seats.get_mut(usize::from(player)) {
                seat.slot = lobby::NO_SLOT;
            }
        }
        assert!(!self.seats[0].human, "nature is nobody's");
        assert!(usize::from(FROM_HOST) >= self.seats.len(), "the host is named by no player");
    }

    /// The engine messages answered from their bytes: 0x25 ends a leave; 0x33 and 0x35 are
    /// answered with their id from this client's slot (`ProcessMessage` lle:10052b68 sets the
    /// response's slot byte from `+0xd8`) and set or clear the pause.
    fn engine_answer(
        &mut self,
        kind: u8,
        datagram: &[u8],
        heard: &mut Heard<'_>,
        out: &mut Outbox,
    ) -> Result<(), Error> {
        if self.seat().is_none() {
            return Ok(());
        }
        if kind == DISCONNECTION_RESPONSE {
            heard.left = self.leaving;
            return Ok(());
        }
        if datagram.len() < crate::index(PAUSE_BYTES) {
            return Err(Error::Message(engine::Error::Truncated));
        }
        let pausing = kind == PAUSE;
        let answer = if pausing { PAUSE_RESPONSE } else { UNPAUSE_RESPONSE };
        let mut response = [0u8; PAUSE_RESPONSE_BYTES as usize];
        response[1..4].copy_from_slice(&[answer, EVERYONE, self.slot]);
        response[4..8].copy_from_slice(&datagram[4..8]);
        out.push(&response);
        // The ids are the host's tick numbers, so they only grow: a pause the network held back
        // past the unpause after it, or one repeated, is answered and changes nothing, where the
        // original would stand paused for good.
        let id = u32::from_le_bytes([datagram[4], datagram[5], datagram[6], datagram[7]]);
        if self.pause_heard.is_some_and(|(last, was)| id < last || (id, pausing) == (last, was)) {
            return Ok(());
        }
        self.pause_heard = Some((id, pausing));
        self.paused = pausing;
        heard.paused = Some(pausing);
        assert_eq!(response[1], kind + 1, "the response's type follows the request's");
        assert!(out.count >= 1, "answered");
        Ok(())
    }

    /// Applies a game tick's migration slot infos (0x7c: world player, slot) to the seats
    /// (`EEMMigrationSlotInfo::Execute` 004b9a20, through `original_migration`). The reading
    /// stops at a message whose size is not known; the caller reads the rest as it can.
    fn apply_slot_infos(&mut self, mut messages: &[u8], count: u8) -> u8 {
        let mut applied = 0u8;
        let local = self.own_player.unwrap_or(0);
        for _ in 0..count {
            let Ok((message, rest)) = original_game::next(messages) else { break };
            messages = rest;
            if message[1] != migration::MIGRATION_SLOT_INFO {
                continue;
            }
            let (player, slot) = (message[5], message[6]);
            // The original's handler finds no person behind nature or a computer's seat.
            if !self.seats.get(usize::from(player)).is_some_and(|s| s.human) {
                continue;
            }
            if migration::apply_slot_info(&mut self.seats, player, slot, local, false).is_some() {
                applied += 1;
            }
        }
        assert!(applied <= count, "one a message at most");
        assert!(!self.seats[0].human, "nature is nobody's");
        applied
    }

    /// A 0x23 sent on its own: the answer to the request.
    fn answer(&mut self, result: i32, block: u8, slot: u8, tick: u32, heard: &mut Heard<'_>) {
        if !matches!(self.joining, Joining::Waiting { .. }) {
            // Seated, a 0x23 that is not ignored ends the stay (`EEClient::HandleMessage`
            // 004b0580, `+0xe1` set).
            let seated = matches!(self.joining, Joining::Joined { .. });
            let ends = crate::original_kick::answer(result, true) != Answer::Ignored;
            if seated && ends {
                heard.dropped = Some(result);
            }
            assert!(heard.dropped.is_none() || seated, "only a seated client is dropped");
            return;
        }
        self.joining.answer(result, slot, tick);
        match self.joining {
            Joining::Joined { .. } => {
                (self.slot, self.block) = (slot, block);
                // The engine's counter goes one below the host's tick, so that tick is the
                // first accepted; the game's counter starts at it (lle:10052b68).
                (self.next, self.counted) = (tick, tick);
                heard.joined = Some((slot, block));
            }
            _ => heard.refused = Some(result),
        }
        assert!(heard.joined.is_some() != heard.refused.is_some(), "one or the other");
        assert!(!matches!(self.joining, Joining::Waiting { .. }), "answered");
    }

    /// The pre-game inputs for everyone or for this client, run as they arrive.
    ///
    /// A message the port cannot size ends the reading, and the tick is still answered, as the
    /// original reads a tick's inputs (`NEMPlayerInput::ImportMessage` lle:1004e01c): each is
    /// made by the factory (`ConvertMemoryToMessage` 1004cfee) at the current offset, and when
    /// none is made the offset stays where it is, so the rest of the count fails at the same
    /// byte and is dropped, while the tick itself is kept and acknowledged. Bytes past the count
    /// are never read. Before, the port refused such a tick whole, which left its join waiting
    /// for an answer the host never had.
    fn run_inputs<'d>(
        &mut self,
        mut messages: &'d [u8],
        count: u8,
        heard: &mut Heard<'d>,
        out: &mut Outbox,
    ) -> Result<(), Error> {
        let total = messages.len();
        for _ in 0..count {
            let Ok((message, rest)) = original_game::next(messages) else { break };
            messages = rest;
            if message[2] != EVERYONE && message[2] != self.slot {
                continue;
            }
            match message[1] {
                original_game::ENGINE_START_GAME => {
                    self.started = true;
                    heard.start = true;
                }
                original_game::ENGINE_CONNECTION_RESPONSE => {
                    let (_, response) = engine::decode(message).map_err(Error::Message)?;
                    if let Engine::ConnectionResponse { result: 0, .. } = response {
                        heard.complete = true;
                    }
                }
                original_game::ENGINE_CONNECTION_CHECK if out.count < CHECKS_ECHOED_MAX => {
                    let (_, check) = engine::decode(message).map_err(Error::Message)?;
                    if let Engine::ConnectionCheck { time } = check {
                        self.send(&Engine::ConnectionCheckResponse { time }, FROM_HOST, out);
                    }
                }
                original_game::ENGINE_CONNECTION_CHECK => {}
                _ => self.run_lobby(message, heard, out)?,
            }
        }
        assert!(messages.len() <= total, "read from the front");
        assert!(heard.load.is_none() || self.slot != lobby::NO_SLOT, "loading when admitted");
        Ok(())
    }

    fn run_lobby<'d>(
        &mut self,
        message: &'d [u8],
        heard: &mut Heard<'d>,
        out: &mut Outbox,
    ) -> Result<(), Error> {
        let (route, decoded) = match lobby::decode(message) {
            Ok(read) => read,
            Err(engine::Error::Kind) if change::is_change(message) => {
                return self.change_lobby(message);
            }
            // Other game messages before the start are not the join's.
            Err(engine::Error::Kind) => return Ok(()),
            Err(error) => return Err(Error::Message(error)),
        };
        let length = u32::try_from(message.len()).expect("inside a datagram");
        match decoded {
            Lobby::GameOptions(_) if length <= OPTIONS_BYTES_MAX => {
                self.options[..message.len()].copy_from_slice(message);
                self.options_length = length;
            }
            // A block from the client itself is not applied (004b0cbe).
            Lobby::PlayerInformation(block) if route.from_slot != self.slot => {
                let at = usize::try_from(block.index).ok().filter(|at| *at < BLOCKS as usize);
                if let (Some(at), true) = (at, length <= BLOCK_BYTES_MAX) {
                    self.blocks[at][..message.len()].copy_from_slice(message);
                    self.block_lengths[at] = length;
                }
            }
            Lobby::LoadPercent { first, percent } => {
                self.percents.note(first, percent);
                self.note_neoee(route.from_slot, percent);
            }
            Lobby::StartLoading { players, seed } => heard.load = Some((players, seed)),
            Lobby::PlayerSlot { index, slot, flag, address } => {
                self.seat_player(index, slot, flag, address);
                heard.player_slot = Some((index, slot));
            }
            // Another mode only lets the drawing go on (`EEMLoadMainScreen::Execute` 004b8250).
            Lobby::LoadMainScreen { mode: 0 } if !self.main_screen => {
                if self.config.neoee {
                    self.send_unit_data(out);
                    self.mark_originals(out);
                }
                self.say_on_screen(out);
                heard.main_screen = true;
                (self.main_screen, self.loaded_wait_ms) = (true, 0);
            }
            _ => {}
        }
        assert!(self.options_length <= OPTIONS_BYTES_MAX, "bounded");
        assert!(self.block_lengths.iter().all(|l| *l <= BLOCK_BYTES_MAX), "bounded");
        Ok(())
    }

    /// This client is on the game screen: 0x98, for the host.
    fn say_on_screen(&self, out: &mut Outbox) {
        let screen = Lobby::LoadMainScreenResponse { slot: self.slot, index: self.block };
        self.send_lobby(&screen, FROM_HOST, out);
        assert_ne!(self.slot, lobby::NO_SLOT, "seated");
        assert!(out.count >= 1, "written");
    }

    /// One option (0x60) or one field of a block (0xaa) of the setup screen, applied to what the
    /// host sent whole; the client's own are not (`EEClient`'s handler 004b0cbe).
    fn change_lobby(&mut self, message: &[u8]) -> Result<(), Error> {
        assert!(change::is_change(message), "one of the two");
        if message[3] == self.slot {
            return Ok(());
        }
        if message[1] != change::BLOCK_CHANGE {
            self.options_length = change::rewrite(&mut self.options, self.options_length, message)
                .map_err(Error::Message)?;
            return Ok(());
        }
        let block = change::decode_block(message).map_err(Error::Message)?.block;
        let Some(at) = usize::try_from(block).ok().filter(|at| *at < BLOCKS as usize) else {
            return Ok(());
        };
        self.block_lengths[at] =
            change::rewrite(&mut self.blocks[at], self.block_lengths[at], message)
                .map_err(Error::Message)?;
        assert!(self.block_lengths[at] <= BLOCK_BYTES_MAX, "bounded");
        Ok(())
    }

    /// A 0x6a: world player `player` plays from network `slot` at `address`; the flag is the
    /// connection's behind-firewall byte (`lobby::Lobby::PlayerSlot`). Nature (player 0) and players past the
    /// table are not seated (the original's receiver indexes its player table, 004b0cbe).
    fn seat_player(&mut self, player: u8, slot: u8, flag: u8, address: &[u8]) {
        let at = usize::from(player);
        if at == 0 || at >= PLAYERS as usize {
            return;
        }
        self.seats[at] = Seat { human: true, slot, firewalled: flag != 0, out: false };
        let kept = address.len().min(ADDRESS_BYTES_MAX as usize);
        let entry = &mut self.addresses[at];
        entry.bytes[..kept].copy_from_slice(&address[..kept]);
        entry.length = u8::try_from(kept).expect("within the buffer");
        if slot == self.slot {
            self.own_player = Some(player);
        }
        assert!(self.seats[at].human, "seated");
        assert!(u32::from(self.addresses[at].length) <= ADDRESS_BYTES_MAX, "bounded");
    }

    /// NeoEE's `LoadUnitData` (0x71) as its client sends it on entering the game: for
    /// everyone, from this client's slot, the unit data 0x92 and the flag 1.
    fn send_unit_data(&self, out: &mut Outbox) {
        let mut message = [0u8; 10];
        message[1..5].copy_from_slice(&[LOAD_UNIT_DATA, EVERYONE, self.slot, 0]);
        message[5..9].copy_from_slice(&NEOEE_UNIT_DATA.to_le_bytes());
        message[9] = NEOEE_UNIT_FLAG;
        out.push(&message);
        assert_eq!(original_game::size(&message), Ok(10), "the size table's");
        assert!(out.count >= 1, "written");
    }

    /// Answers a tick no newer than the last, without running it
    /// (`ProcessCommunicationsTickMessage` lle:10052a16): the last response again when it is
    /// that tick's, else a bare one with the tick's number, which is not kept. So a client that
    /// just came back to a migrated host acknowledges the tick before the one its 0x38 named:
    /// NeoEE counts empty ticks while it waits for the others and sends the last of them to
    /// whoever returns, and drops a client that never answers it (seen live, 2026-12-22).
    fn respond_again(&self, number: u32, out: &mut Outbox) {
        assert!(number < self.next, "an old tick");
        if self.response_length > 0 && number.wrapping_add(1) == self.next {
            out.push(&self.response[..crate::index(self.response_length)]);
        } else {
            self.send(&self.response_to(number), EVERYONE, out);
        }
        assert!(out.count >= 1, "always answered");
    }

    /// A bare acknowledgement (0x27) of tick `number`: the counter, the tick, an average PT time
    /// of 0 and no inputs, as NeoEE's client sends it.
    fn response_to(&self, number: u32) -> Engine<'static> {
        assert!(self.seat().is_some(), "only a seated client answers");
        assert!(!self.reconnecting, "nothing before the 0x38");
        Engine::TickResponse { first: self.counted, number, second: 0, count: 0, messages: &[] }
    }

    /// The acknowledgement of a new tick, kept for a repeat.
    fn respond(&mut self, number: u32, out: &mut Outbox) {
        let route = Route { for_slot: EVERYONE, from_slot: self.slot };
        let response = self.response_to(number);
        let length = engine::encode(route, &response, &mut self.response).expect("15 bytes");
        self.response_length = length;
        out.push(&self.response[..crate::index(length)]);
        assert_eq!(length, RESPONSE_BYTES, "a bare response");
        assert_eq!(self.next, number.wrapping_add(1), "acknowledges what it accepted");
    }

    fn send(&self, message: &Engine<'_>, for_slot: u8, out: &mut Outbox) {
        let route = Route { for_slot, from_slot: self.slot };
        let length = engine::encode(route, message, out.next()).expect("short");
        out.commit(length);
        assert!(length >= engine::HEADER_BYTES, "a header");
        assert!(out.count >= 1, "written");
    }

    fn send_lobby(&self, message: &Lobby<'_>, for_slot: u8, out: &mut Outbox) {
        let route = Route { for_slot, from_slot: self.slot };
        let length = lobby::encode(route, message, out.next()).expect("short");
        out.commit(length);
        assert!(length > original_game::HEADER_BYTES, "a body");
        assert!(out.count >= 1, "written");
    }
}

/// The removals (0x2b) a tick carries for everyone: each one's first byte (the removed world
/// player, or 0xfe for the host; `original_server_game`'s `remove`), whether it was out of sync
/// and whether it was exiting. The host queues removals as inputs
/// (`RemovePlayerFromGameInProgress` lle:1005499e).
fn removals_in(mut messages: &[u8], count: u8) -> Removals {
    let mut removals = Removals::default();
    for _ in 0..count {
        let Ok((message, rest)) = original_game::next(messages) else { break };
        messages = rest;
        if message[1] == original_game::ENGINE_REMOVE_PLAYER && message[2] == EVERYONE {
            assert_eq!(message.len(), 8, "a header and four bytes");
            removals.push((message[4], message[5] != 0, message[6] != 0));
        }
    }
    assert!(messages.len() <= crate::index(engine::CLIENT_RECEIVE_BYTES_MAX), "a tick's inputs");
    removals
}

/// Whether a tick's removals take the host out of its own game, voted out of sync or booted. An
/// original host goes on sending ticks after that one, and the peer elected to host leaves it
/// before the others do, so they ran a tick or two more than it and the next vote removed them
/// (seen with NeoEE hosting two port players, 2026-12-22). No tick goes out before everyone has
/// answered the last, so a client that leaves this one unanswered stops that host for every peer,
/// the original's too, and all go on from the same tick **[port]**. A host that is exiting sends
/// no more, and is answered, as the port's stays until it is ([`crate::original_server`]).
fn removes_host(removals: &Removals) -> bool {
    removals.iter().any(|(player, _, exiting)| player == FROM_HOST && !exiting)
}

/// What the caller sends.
impl Guest<'_> {
    /// The game loaded, as world player `player`: 0x5e, said again by [`Guest::elapse`] until
    /// the host answers ([`LOADED_RESEND_MS`]).
    pub fn loaded(&mut self, player: u8, out: &mut Outbox) {
        assert_ne!(self.slot, lobby::NO_SLOT, "admitted before loading");
        let response = Lobby::StartLoadingResponse { slot: self.slot, player, unread: 0 };
        self.send_lobby(&response, EVERYONE, out);
        self.loaded_as = Some(player);
        self.loaded_wait_ms = 0;
        assert!(out.count >= 1, "written");
    }

    /// Keeps how much of [`NEOEE_LOADING`] the peer in network slot `slot` has said (0x94), as
    /// every port reads it from the same ticks, before the 0x6a's come.
    fn note_neoee(&mut self, slot: u8, percent: u32) {
        let Some(at) = neoee_slot(slot) else { return };
        let said = &mut self.neoee_loading[at];
        let expected = NEOEE_LOADING.get(usize::from(*said)).copied();
        *said = if expected == Some(percent) { *said + 1 } else { NOT_NEOEE };
        assert!(*said == NOT_NEOEE || usize::from(*said) <= NEOEE_LOADING.len(), "a part of it");
        assert!(at < self.neoee_loading.len(), "a slot");
    }

    /// Whether the peer in network slot `slot` loaded as NeoEE does.
    fn loads_as_neoee(&self, slot: u8) -> bool {
        let said = neoee_slot(slot).map_or(NOT_NEOEE, |at| self.neoee_loading[at]);
        assert!(said == NOT_NEOEE || usize::from(said) <= NEOEE_LOADING.len(), "a part of it");
        usize::from(said) == NEOEE_LOADING.len()
    }

    /// Marks the other NeoEE players as unable to host when NeoEE hosts, which marks nobody, as a
    /// port host does itself (`Server::pass_over`): NeoEE elected with others left never resumes
    /// (`notes/neoee_host.md` 5.2). Each mark is the host's own 0x6a again with the flag
    /// set. The
    /// original's host queues a client's 0x6a for everyone (`FilterPlayerInput` 004c3b92) and
    /// neither side asks who sent it (004b0cbe, 004c3f1a); it runs in the order it came, before
    /// the 0x98 that follows it, so before the start, which waits for that. Sent once, as one
    /// said again could come after the start, and applied when the tick brings it back, like
    /// everyone else. Nothing is sent when the host is not known to be NeoEE or the game has
    /// started, nor for a player whose flag is set already **[port]**.
    fn mark_originals(&self, out: &mut Outbox) {
        assert!(self.config.neoee, "a NeoEE game's");
        if self.started || !self.loads_as_neoee(FROM_HOST) {
            return;
        }
        for player in 1..PLAYERS {
            let at = crate::index(player);
            let Seat { human, slot, firewalled, .. } = self.seats[at];
            let other = human && !firewalled && slot != FROM_HOST && slot != self.slot;
            if !other || !self.loads_as_neoee(slot) || !out.room() {
                continue;
            }
            let address = &self.addresses[at];
            let address = &address.bytes[..usize::from(address.length)];
            let index = u8::try_from(player).expect("a world player");
            self.send_lobby(&Lobby::PlayerSlot { index, slot, flag: 1, address }, EVERYONE, out);
        }
        assert!(out.count <= OUTBOX_DATAGRAMS, "within the outbox");
    }

    /// How far this client's loading is (`AdvanceLoadingProgress_006620a1`): a 0x94 for
    /// everyone, from its row of the loading screen, which the host's next tick carries.
    pub fn load_percent(&mut self, row: u8, percent: u8, out: &mut Outbox) {
        assert_ne!(self.slot, lobby::NO_SLOT, "admitted before loading");
        assert!(u32::from(row) < BLOCKS && percent <= 100, "a row and a percent");
        let (first, percent) = (u32::from(row), u32::from(percent));
        self.percents.note(first, percent);
        self.send_lobby(&Lobby::LoadPercent { first, percent }, EVERYONE, out);
        assert!(out.count >= 1, "written");
    }

    /// Everyone's progress loading, by the loading screen's rows.
    pub fn percents(&self) -> &lobby::Percents {
        &self.percents
    }

    /// The checksum of the state before game tick `number`: 0x32, under the number the host
    /// counts that tick by. The original's client reports its own count (005470b0) and its host
    /// compares the counts as they are (lle:10054154), so once a new host has counted on while it
    /// waited, it compares different ticks and removes a player who agrees with it. The port adds
    /// what its count lacks, known since the 0x38 **[port]**. A host that is a port adds it for
    /// everyone (`Server::reported`), but never past its last tick, so a report already set right
    /// stays; one tick alone could be added twice, and is left to that host: NeoEE, whose clients
    /// all wait 7 s before they return, is never only one ahead.
    pub fn checksummed(&self, number: u32, value: u32, out: &mut Outbox) {
        assert!(number < self.counted, "a tick already counted");
        let lacking = if self.lacking > 1 { self.lacking } else { 0 };
        let message =
            Engine::WorldChecksumResponse { first: number.saturating_add(lacking), second: value };
        self.send(&message, EVERYONE, out);
        assert!(out.count >= 1, "written");
    }

    /// The answer once the games a tick asked for are saved (`EEPhysics::AnswerPendingQueries`
    /// 005478bb): 0x9a with the last request's wait id, for the host, from this client's slot
    /// (`crate::original_save::answer`).
    pub fn saved(&self, wait_id: u32, out: &mut Outbox) -> Result<(), Error> {
        let mut message = [0u8; 16];
        let size = crate::original_save::answer(wait_id, self.slot, &mut message)
            .map_err(|_| Error::Inputs(original_game::Error::Count))?;
        self.input(&message[..crate::index(size)], out)?;
        assert_eq!(size, 9, "a header and the wait id");
        assert!(out.count >= 1, "written");
        Ok(())
    }

    /// One of the local player's game messages (`ProcessLocalUserInput`), whole, header
    /// included: it goes on its own, from this client's slot. A message that does not read
    /// as one whole game message is refused.
    pub fn input(&self, message: &[u8], out: &mut Outbox) -> Result<(), Error> {
        let (whole, rest) = original_game::next(message).map_err(Error::Inputs)?;
        if !rest.is_empty() || self.slot == lobby::NO_SLOT {
            return Err(Error::Inputs(original_game::Error::Count));
        }
        // No host reads more than a client does, so one longer would reach nobody.
        if whole.len() > crate::index(DATAGRAM_BYTES_MAX) {
            return Err(Error::Inputs(original_game::Error::Count));
        }
        let target = out.next();
        target[..whole.len()].copy_from_slice(whole);
        target[3] = self.slot;
        out.commit(u32::try_from(whole.len()).expect("a datagram"));
        assert_eq!(whole.len(), message.len(), "one whole message");
        assert!(out.count >= 1, "written");
        Ok(())
    }

    /// Leaving the game: 0x24 with is-exiting set, for the host. The host answers 0x25
    /// ([`Heard::left`]) and tells the others with 0x2b (`notes/network_transport.md` 7). The
    /// original lets a 0x24 through even while paused (`ProcessUserInputMessage` lle:10052903).
    pub fn leave(&mut self, out: &mut Outbox) {
        self.send(&Engine::Disconnection { exiting: true }, FROM_HOST, out);
        self.leaving = true;
        assert!(out.count >= 1, "written");
        assert!(self.config.attempts >= 1, "configured");
    }

    /// Asks the host to pause or go on: `NEMClientRequestPause` (0x39), a bare header whose
    /// constructor (lle:10008d7d) addresses it to everyone (0xff), from this client's slot. The
    /// host's `FilterPlayerInput` (004c3b92) hands it to its interface rather than queueing it,
    /// and the host toggles its pause. Both 1.13's client and NeoEE's send it from the game
    /// menu's Pause Game (`EEUIEMGOEPauseGame::ProcessEvent` 005d0890, outside the export, read
    /// from the binary, the same code at that address in NeoEE's executable): on a client whose
    /// game has begun (its `+0x10` above 0) it builds one and sends it with the client's virtual
    /// `+0x18` to 0xff; on the host it posts its own pause instead. Nothing while unseated.
    pub fn request_pause(&self, out: &mut Outbox) -> bool {
        if self.seat().is_none() || self.slot == lobby::NO_SLOT {
            return false;
        }
        let before = out.count;
        out.push(&[0, REQUEST_PAUSE, EVERYONE, self.slot]);
        assert_eq!(out.count, before + 1, "one datagram");
        assert!(self.slot != EVERYONE, "from a slot");
        true
    }

    /// The election after the host was lost (`EEAServerMigration::Execute` 0040529a, run once
    /// the owed physics ticks have run): every peer walks the same seats, so all agree. `out`
    /// says whether a world player is out of the game (`+0x467`). `None` when this client was
    /// never named by a 0x6a.
    pub fn elect(&mut self, out: &dyn Fn(u8) -> bool) -> Option<Outcome> {
        let local = self.own_player?;
        for (index, seat) in self.seats.iter_mut().enumerate() {
            seat.out = seat.human && out(u8::try_from(index).expect("a world player"));
        }
        let outcome = migration::elect(&mut self.seats, local);
        assert!(outcome.is_none() || self.seats.iter().any(|s| s.slot == FROM_HOST), "a host");
        assert!(!self.seats[0].human, "nature is nobody's");
        outcome
    }

    /// After the election chose another peer and [`migration::CLIENT_WAIT_MS`] passed, the
    /// reconnection request to the new host (0x37: this client's game counter and its world
    /// player), from no slot (`+0xd8` is set to 0xff first). Ticks wait for the answer (0x38).
    pub fn reconnect(&mut self, out: &mut Outbox) -> Option<u8> {
        let player = self.own_player?;
        self.seat()?;
        let request = Engine::ReconnectionRequest { tick: self.counted, player: u32::from(player) };
        let route = Route { for_slot: EVERYONE, from_slot: lobby::NO_SLOT };
        let length = engine::encode(route, &request, out.next()).expect("twelve bytes");
        out.commit(length);
        self.reconnecting = true;
        assert_eq!(length, engine::HEADER_BYTES + 8, "two words");
        assert!(self.seat().is_some(), "still joined");
        Some(player)
    }
}

/// The result a refused join names, in words.
pub fn refusal(result: i32) -> &'static str {
    let words = match result {
        join::NAME_TAKEN => "the name is taken",
        join::NO_ROOM => "no room, or not invited",
        join::WRONG_VERSION => "another version string",
        join::DIFFERENT_DATA => "another content checksum (different game data)",
        join::ALREADY_STARTED => "the game has started",
        _ => "refused",
    };
    assert!(!words.is_empty(), "words");
    assert!(result != join::ACCEPTED || words == "refused", "an acceptance is no refusal");
    words
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::original_host::{Config as PuppetConfig, Event, Outbox as HostOutbox, Puppet};
    use std::vec::Vec;

    fn bytes(hex: &str) -> Vec<u8> {
        let digits: Vec<u8> = hex.bytes().filter(u8::is_ascii_hexdigit).collect();
        let value = |d: u8| u8::try_from((d as char).to_digit(16).unwrap()).unwrap();
        digits.chunks(2).map(|p| value(p[0]) << 4 | value(p[1])).collect()
    }

    /// NeoEE's own claim, as its 0x22 carried it in every capture.
    fn neoee(name: &'static [u8]) -> Config<'static> {
        Config {
            name,
            version: b"v2.00.3750",
            content: 0x140f_4ea6,
            behind_firewall: true,
            attempts: 5,
            neoee: true,
        }
    }

    /// Every datagram in `out`, with the cipher key byte cleared.
    fn sent(out: &Outbox) -> Vec<Vec<u8>> {
        out.iter()
            .map(|d| {
                let mut d = d.to_vec();
                d[0] = 0;
                d
            })
            .collect()
    }

    /// An empty pre-game tick numbered `number`, as the puppet host sent while waiting.
    fn idle_tick(number: u32) -> Vec<u8> {
        let mut tick = bytes("0026fffe00000000ff14000000");
        tick[4..8].copy_from_slice(&number.to_le_bytes());
        tick
    }

    fn response(counter: u32, number: u32) -> Vec<u8> {
        let mut answer = bytes("0027ff01 00000000 00000000 0000 00");
        answer[4..8].copy_from_slice(&counter.to_le_bytes());
        answer[8..12].copy_from_slice(&number.to_le_bytes());
        answer
    }

    /// The port's client answers the host's datagrams of `game/parity/neoee-5.log` byte for
    /// byte as NeoEE's client did there (key bytes aside): the request, a 0x27 counting each
    /// pre-game tick at once, 0x5e when loaded, 0x98 before the tick's 0x27 on 0x97, the game
    /// tick answered with the counter before it counts, then its 0x32.
    #[test]
    fn it_answers_as_neoee_answered_the_ports_host() {
        let mut guest = Guest::new(neoee(b"Unknown1500"));
        let mut out = Outbox::default();
        assert_eq!(guest.elapse(0, &mut out), Step::Send);
        let request = "0022ffff010c00000076322e30302e3337353000000d000000556e6b6e6f776e313530300000\
                       a64e0f14";
        assert_eq!(sent(&out), [bytes(request)]);
        let accept = bytes("0023fffe010000000101010000000c00000076322e30302e333735300000");
        let mut out = Outbox::default();
        let heard = guest.receive(&accept, &mut out).unwrap();
        assert_eq!(heard.joined, Some((1, 1)), "slot 1, block 1");
        assert_eq!(out.count, 0, "nothing answers a 0x23");
        for number in 1..=6 {
            let mut out = Outbox::default();
            guest.receive(&idle_tick(number), &mut out).unwrap();
            assert_eq!(sent(&out), [response(number + 1, number)], "tick {number}");
        }
        let loading = bytes("0026fffe07000000ff14000001005dfffe000139300000");
        let mut out = Outbox::default();
        let heard = guest.receive(&loading, &mut out).unwrap();
        assert_eq!(heard.load, Some((1, 12345)), "one human, the seed");
        assert_eq!(sent(&out), [response(8, 7)]);
        let mut out = Outbox::default();
        guest.loaded(1, &mut out);
        assert_eq!(sent(&out), [bytes("005eff0100010100")]);
        for number in 8..=9 {
            let mut out = Outbox::default();
            guest.receive(&idle_tick(number), &mut out).unwrap();
            assert_eq!(sent(&out), [response(number + 1, number)]);
        }
        let screen = bytes(
            "0026fffe0a000000ff14000002006afffe000101000b00000031302e302e302e313200000097fffe0000",
        );
        let mut out = Outbox::default();
        let heard = guest.receive(&screen, &mut out).unwrap();
        assert_eq!(heard.player_slot, Some((1, 1)));
        assert!(heard.main_screen);
        assert_eq!(
            sent(&out),
            [bytes("0071ff01009200000001"), bytes("0098fe01000101"), response(11, 10)],
            "0x71 and 0x98 first, as NeoEE sent them"
        );
        let start = bytes("0026fffe0b000000ff14000001002dfffe5d1d0000");
        let mut out = Outbox::default();
        let heard = guest.receive(&start, &mut out).unwrap();
        assert!(heard.start && guest.started() && !guest.granted(), "started, nothing granted");
        assert_eq!(sent(&out), [response(12, 11)]);
        let game = bytes("0026fffe0c0000000114010000");
        let mut out = Outbox::default();
        let tick = guest.receive(&game, &mut out).unwrap().tick.unwrap();
        assert_eq!((tick.number, tick.ticks, tick.rate, tick.checksum), (12, 1, 20, true));
        assert!(guest.granted(), "the first physics tick");
        assert_eq!(sent(&out), [response(12, 12)], "the counter before the tick counts");
        let mut out = Outbox::default();
        guest.checksummed(tick.number, 0x1d61_54eb, &mut out);
        assert_eq!(sent(&out), [bytes("0032ff010c000000eb54611d")]);
        let mut out = Outbox::default();
        assert!(guest.receive(&game, &mut out).unwrap().tick.is_none(), "not run again");
        assert_eq!(sent(&out), [response(12, 12)], "the same answer again");
    }

    /// A NeoEE host that has taken more than 3 s before it loads packs its connection check
    /// (0x29) in a tick with the lobby's messages. A join it hosted on 2026-12-23 had one
    /// between the end of the joins and the options sent to the newcomer, with the tick before,
    /// which also held the options, older than the admission's. The check is echoed and what
    /// follows it is read, so the start to load finds the options and blocks.
    #[test]
    fn a_connection_check_in_a_tick_hides_nothing() {
        let mut guest = Guest::new(neoee(b"Guest"));
        guest.elapse(0, &mut Outbox::default());
        let accept = bytes("0023fffe010000000100010000000c00000076322e30302e333735300000");
        guest.receive(&accept, &mut Outbox::default()).unwrap();
        let options = "a900fe00010100020000000900000003000000000000000200000001010300000000\
                       030000000100000000d007000001000000000f0000004d65646974657272616e65616e0000";
        let block = "5b00fe000100000001000000030000000700000047756573740000\
                     00000000000000000100000014000000010000";
        let of = |kind: &str| std::format!("00{kind}");
        let mut out = Outbox::default();
        let old = std::format!("0026fffe00000000ff78000001{}", of(options));
        guest.receive(&bytes(&old), &mut out).unwrap();
        assert!(guest.options().is_none(), "a tick before the admission's is not run");
        let check = "0029fffe165fd6a0";
        let tick = std::format!("0026fffe01000000ff78000003{check}{}{}", of(options), of(block));
        let mut out = Outbox::default();
        guest.receive(&bytes(&tick), &mut out).unwrap();
        let mut answer = response(2, 1);
        answer[3] = 0; // From network slot 0.
        assert_eq!(sent(&out), [bytes("002afe00165fd6a0"), answer]);
        assert_eq!(guest.options().map(|o| o.map), Some(&b"Mediterranean"[..]));
        assert_eq!(guest.block(1).map(|b| b.name), Some(&b"Guest"[..]));
        // The start to load behind another check is heard too.
        let load = bytes(&std::format!("0026fffe02000000ff78000002{check}005dfffe0002ad2e0000"));
        let heard = guest.receive(&load, &mut Outbox::default()).unwrap();
        assert_eq!(heard.load, Some((2, 11949)));
    }

    /// The check comes every 3 s from the first join on, so with many people joining several fall
    /// among the start's messages. Two at each position of the start, and one at every position
    /// at once, hide nothing from the guest that joined first or the one that joined last, and
    /// each is echoed, up to four a tick.
    #[test]
    fn checks_anywhere_in_the_start_hide_nothing() {
        let check = "0029fffe165fd6a0";
        for slot in [0u8, 6] {
            let options = |to: u8| {
                std::format!(
                    "00a9{to:02x}fe00010100020000000900000003000000000000000200000001010300000000\
                     030000000100000000d00700000100000000080000005465737465720000"
                )
            };
            let block = |to: u8, at: u8| {
                std::format!(
                    "005b{to:02x}fe00{at:02x}00000001000000030000000700000047756573740000\
                     00000000000000000100000014000000010000"
                )
            };
            let complete = |to: u8| {
                std::format!(
                    "0023{to:02x}fe0000000001{to:02x}000000000c00000076322e30302e333735300000"
                )
            };
            // What another newcomer is sent goes by, then this one's own, then the load.
            let start = [
                block(9, 2),
                complete(9),
                options(slot),
                block(slot, 0),
                block(0xff, 1),
                complete(slot),
                "005dfffe0002ad2e0000".into(),
            ];
            let positions = start.len() + 1;
            for case in 0..=positions {
                let mut inputs: Vec<std::string::String> = Vec::new();
                for at in 0..positions {
                    let checks = if case == positions { 1 } else { 2 * usize::from(case == at) };
                    inputs.extend((0..checks).map(|_| check.into()));
                    inputs.extend(start.get(at).cloned());
                }
                let mut guest = Guest::new(neoee(b"Guest"));
                guest.elapse(0, &mut Outbox::default());
                let accept = std::format!(
                    "0023fffe0100000001{slot:02x}000000000c00000076322e30302e333735300000"
                );
                guest.receive(&bytes(&accept), &mut Outbox::default()).unwrap();
                let count = inputs.len();
                let tick =
                    bytes(&std::format!("0026fffe00000000ff780000{count:02x}{}", inputs.concat()));
                let mut out = Outbox::default();
                let heard = guest.receive(&tick, &mut out).unwrap();
                assert_eq!(heard.load, Some((2, 11949)), "slot {slot}, case {case}");
                assert!(heard.complete, "slot {slot}, case {case}");
                assert_eq!(guest.options().map(|o| o.map), Some(&b"Tester"[..]));
                assert!(guest.block(0).is_some() && guest.block(1).is_some());
                assert!(guest.block(2).is_none(), "another's");
                let echoes = sent(&out).iter().filter(|d| d[1] == 0x2a).count();
                assert_eq!(echoes, (count - start.len()).min(4), "echoed, up to four a tick");
            }
        }
    }

    /// A double click selects every unit of a kind in one message (0x96, `EEMSelectTheseUnits`
    /// 004bcdee), and NeoEE's host sends as many as a tick carries, 131 (`SendCommunicationsTick`
    /// lle:10054ab8). The guest runs a tick with 121, 125 and 131 of them, which it used to
    /// refuse past 120, and the selection holds them all.
    #[test]
    fn a_tick_selecting_as_many_units_as_it_carries_runs() {
        use crate::original_orders::{NO_ACTIONS, Selections};
        for count in [120u8, 121, 125, 131] {
            let mut guest = Guest::new(neoee(b"Unknown1500"));
            guest.elapse(0, &mut Outbox::default());
            let accept = bytes("0023fffe010000000101010000000c00000076322e30302e333735300000");
            guest.receive(&accept, &mut Outbox::default()).unwrap();
            let start = bytes("0026fffe01000000ff14000001002dfffe5d1d0000");
            assert!(guest.receive(&start, &mut Outbox::default()).unwrap().start);
            let mut game = bytes("0026fffe020000000114000001");
            game.extend([0, original_game::SELECT_UNITS, 0xff, 2, 0, count, 0, 0, 0]);
            (1..=count).for_each(|id| game.extend([id, 0, 0, 1]));
            let mut out = Outbox::default();
            let tick = guest.receive(&game, &mut out).unwrap().tick.expect("a tick to run");
            assert_eq!(sent(&out).len(), 1, "answered");
            assert_eq!((tick.count, tick.inputs.len()), (1, 9 + 4 * usize::from(count)));
            let mut selections = std::boxed::Box::new(Selections::default());
            let mut actions = std::boxed::Box::new(NO_ACTIONS);
            selections.apply(1, tick.inputs, &mut actions).unwrap();
            assert_eq!(selections.selected(1).len(), usize::from(count), "all selected");
        }
    }

    /// A refusal ends the join with the host's result; ticks before an admission are dropped
    /// unanswered, and 0x29 is echoed once joined.
    #[test]
    fn refusals_and_checks() {
        let mut guest = Guest::new(neoee(b"Probe"));
        let mut out = Outbox::default();
        guest.elapse(0, &mut out);
        let mut out = Outbox::default();
        assert!(guest.receive(&idle_tick(1), &mut out).unwrap() == Heard::default());
        assert_eq!(out.count, 0, "not admitted: dropped");
        let mut refused = [0u8; 64];
        let message = Engine::ConnectionResponse {
            result: join::WRONG_VERSION,
            unread: 0xff,
            slot: 0xff,
            tick: 0,
            version: b"v2.00.6345",
        };
        let route = Route { for_slot: EVERYONE, from_slot: FROM_HOST };
        let length = engine::encode(route, &message, &mut refused).unwrap() as usize;
        let heard = guest.receive(&refused[..length], &mut out).unwrap();
        assert_eq!(heard.refused, Some(join::WRONG_VERSION));
        assert_eq!(guest.joining(), Joining::Refused { result: join::WRONG_VERSION });
        assert_eq!(refusal(join::WRONG_VERSION), "another version string");
        let mut joined = Guest::new(neoee(b"Probe"));
        joined.elapse(0, &mut out);
        let accept = bytes("0023fffe010000000101010000000c00000076322e30302e333735300000");
        joined.receive(&accept, &mut out).unwrap();
        let mut check = [0u8; 8];
        engine::encode(route, &Engine::ConnectionCheck { time: 9000 }, &mut check).unwrap();
        let mut out = Outbox::default();
        joined.receive(&check, &mut out).unwrap();
        assert_eq!(sent(&out), [bytes("002afe0128230000")], "the host's time echoed");
    }

    /// Against the port's own puppet of the original host: admitted, the options and the 16
    /// blocks kept as sent, loaded, started and every granted tick answered with a checksum.
    #[test]
    fn it_plays_against_the_puppet_host() {
        let options = GameOptions {
            custom_civilizations: 0,
            unapplied: 0,
            cheats: 0,
            difficulty: 1,
            ending_epoch: 14,
            speed: 0,
            game_type: lobby::GAME_SCENARIO,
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
        let config = PuppetConfig {
            options,
            seed: 77,
            host_name: b"Port",
            host_address: b"10.0.0.1",
            rate: 20,
            grant: 1,
            ticks_max: 12,
            first_number: 5,
            resend_ms: 1000,
            interval_ms: 0,
            checksum_wait_ms: 3000,
            keepalive_ms: 1000,
            lobby_ms: 0,
        };
        let mut puppet = Puppet::new(config);
        let mut guest = Guest::new(Config { version: b"1.13.0042", content: 42, ..neoee(b"P") });
        let mut inbox: Vec<Vec<u8>> = Vec::new();
        let mut first = Outbox::default();
        guest.elapse(0, &mut first);
        inbox.extend(first.iter().map(<[u8]>::to_vec));
        let (mut checksums, mut ran) = (Vec::new(), 0u32);
        for _ in 0..10_000 {
            let mut out = HostOutbox::default();
            let event = match inbox.pop() {
                Some(datagram) => puppet.receive(&datagram, b"10.0.0.2", &mut out).unwrap(),
                None => puppet.elapse(250, &mut out),
            };
            if let Event::Checksum { tick, value, .. } = event {
                checksums.push((tick, value));
            }
            if puppet.done() {
                break;
            }
            for datagram in out.iter() {
                let mut back = Outbox::default();
                let heard = guest.receive(datagram, &mut back).unwrap();
                inbox.extend(back.iter().map(<[u8]>::to_vec));
                let mut extra = Outbox::default();
                if heard.load.is_some() {
                    guest.loaded(1, &mut extra);
                }
                if let Some(tick) = heard.tick {
                    if tick.checksum {
                        guest.checksummed(tick.number, 1000 + ran, &mut extra);
                    }
                    ran += u32::from(tick.ticks);
                }
                inbox.extend(extra.iter().map(<[u8]>::to_vec));
            }
        }
        assert!(puppet.done(), "every tick granted and answered");
        let expected: Vec<(u32, u32)> = (0..12).map(|k| (k, 1000 + k)).collect();
        assert_eq!(checksums, expected);
        assert_eq!(guest.options().map(|o| o.map), Some(&b"probe.scn"[..]), "0xa9 kept");
        for index in 0..16 {
            assert!(guest.block(index).is_some(), "block {index} kept");
        }
        assert_eq!(guest.block(1).map(|b| b.name), Some(&b"P"[..]), "its own block");
    }

    /// The setup screen's single changes reach the options and the blocks kept, but not those
    /// the client sent itself (004b0cbe), nor a block past the sixteenth.
    #[test]
    fn single_changes_reach_what_was_kept() {
        let mut guest = admitted();
        let (slot, mut heard, mut out) = (guest.slot, Heard::default(), Outbox::default());
        let mut bytes = [0u8; 128];
        let route = Route { for_slot: slot, from_slot: 0xfe };
        let block = PlayerInformation {
            index: 2,
            kind: lobby::BLOCK_OPEN,
            saved_kind: 0,
            name: b"",
            unread: 0,
            colour: 2,
            team: 0,
            citizens: 0,
            ready: 0,
            local: 0,
            last: 1,
        };
        let length = lobby::encode(route, &Lobby::PlayerInformation(block), &mut bytes).unwrap();
        guest.run_lobby(&bytes[..length as usize], &mut heard, &mut out).unwrap();
        let mut send = |from: u8, value: u32, block: u32| {
            let change = change::BlockChange { value, field: 2, other: 0, block };
            let length = change::encode_block(from, &change, &mut bytes);
            let (mut heard, mut out) = (Heard::default(), Outbox::default());
            guest.run_lobby(&bytes[..length as usize], &mut heard, &mut out).unwrap();
            guest.block(2).map(|b| b.colour)
        };
        assert_eq!(send(0xfe, 7, 2), Some(7), "the host's change");
        assert_eq!(send(slot, 9, 2), Some(7), "its own is not applied");
        assert_eq!(send(0xfe, 9, 16), Some(7), "no such block");
    }

    /// One of the player's game messages goes on its own from the client's slot; anything but
    /// one whole message is refused.
    #[test]
    fn inputs_go_from_the_clients_slot() {
        let mut guest = Guest::new(neoee(b"Probe"));
        let mut out = Outbox::default();
        assert!(guest.input(&bytes("0071ff0000920000000001"), &mut out).is_err(), "not joined");
        guest.elapse(0, &mut out);
        let accept = bytes("0023fffe010000000101010000000c00000076322e30302e333735300000");
        let mut out = Outbox::default();
        guest.receive(&accept, &mut out).unwrap();
        guest.input(&bytes("0071ff00009200000001"), &mut out).unwrap();
        assert_eq!(sent(&out), [bytes("0071ff01009200000001")], "NeoEE's 0x71, from slot 1");
        let mut out = Outbox::default();
        assert!(guest.input(&bytes("0071ff000092000000"), &mut out).is_err(), "short");
        assert_eq!(out.count, 0, "nothing written");
    }

    /// A guest admitted into slot 1, block 1.
    fn admitted() -> Guest<'static> {
        let mut guest = Guest::new(neoee(b"Probe"));
        let mut out = Outbox::default();
        guest.elapse(0, &mut out);
        let accept = bytes("0023fffe010000000101010000000c00000076322e30302e333735300000");
        guest.receive(&accept, &mut out).unwrap();
        assert!(guest.seat().is_some());
        guest
    }

    /// A pre-game tick numbered `number` carrying `inputs` (`count` messages).
    fn tick_with(number: u32, ticks: u8, count: u8, inputs: &[u8]) -> Vec<u8> {
        let mut tick = bytes("0026fffe00000000ff14000000");
        tick[4..8].copy_from_slice(&number.to_le_bytes());
        tick[8] = ticks;
        tick[12] = count;
        tick.extend_from_slice(inputs);
        tick
    }

    /// A pre-game tick holding a message the port cannot size is read as the original reads
    /// one (`NEMPlayerInput::ImportMessage` lle:1004e01c): the inputs before it run, the rest of
    /// the count is dropped, and the tick is answered all the same, so the host never waits on
    /// this client for it; bytes past the count are not read and do not refuse the tick.
    #[test]
    fn a_pre_game_tick_with_an_unknown_message_is_read_up_to_it_and_answered() {
        let mut guest = admitted();
        let start = bytes("002dfffe5d1d0000");
        let unknown = bytes("0045fffe00");
        let mut inputs = start.clone();
        inputs.extend_from_slice(&unknown);
        inputs.extend_from_slice(&start);
        let mut out = Outbox::default();
        let tick = tick_with(1, 0xff, 3, &inputs);
        let heard = guest.receive(&tick, &mut out).unwrap();
        assert!(heard.start, "the start before the unknown message ran");
        assert!(guest.started());
        assert_eq!(sent(&out), [response(2, 1)], "answered");
        let mut guest = admitted();
        let mut out = Outbox::default();
        let tick = tick_with(1, 0xff, 2, &unknown);
        let heard = guest.receive(&tick, &mut out).unwrap();
        assert!(!heard.start && !guest.started(), "nothing read past the unknown message");
        assert_eq!(sent(&out), [response(2, 1)], "answered all the same");
        let mut padded = start.clone();
        padded.extend_from_slice(&[0, 0, 0]);
        let mut out = Outbox::default();
        let tick = tick_with(2, 0xff, 1, &padded);
        let heard = guest.receive(&tick, &mut out).unwrap();
        assert!(heard.start, "the counted message read");
        assert_eq!(sent(&out), [response(3, 2)], "bytes past the count left unread");
    }

    /// The engine's answers: a pause (0x33) and an unpause (0x35) are answered with their id
    /// from the client's slot (lle:10052b68), a short one is refused, and the host's 0x25 is
    /// a leave's answer only after this client sent its 0x24.
    #[test]
    fn pauses_are_answered_and_leaves_acknowledged() {
        let mut guest = admitted();
        let mut out = Outbox::default();
        let pause = bytes("0033fffe 07000000 00000000");
        let heard = guest.receive(&pause, &mut out).unwrap();
        assert_eq!(heard.paused, Some(true));
        assert!(guest.paused());
        assert_eq!(sent(&out), [bytes("0034ff01 07000000")], "the id back");
        let mut out = Outbox::default();
        let unpause = bytes("0035fffe 08000000 00000000");
        let heard = guest.receive(&unpause, &mut out).unwrap();
        assert_eq!((heard.paused, guest.paused()), (Some(false), false));
        assert_eq!(sent(&out), [bytes("0036ff01 08000000")]);
        assert!(guest.receive(&bytes("0033fffe 0700"), &mut out).is_err(), "short");
        let mut out = Outbox::default();
        assert!(!guest.receive(&bytes("0025fffe00000000"), &mut out).unwrap().left, "not asked");
        guest.leave(&mut out);
        assert_eq!(sent(&out), [bytes("0024fe0101")], "0x24, exiting, for the host");
        assert!(guest.receive(&bytes("0025fffe00000000"), &mut out).unwrap().left);
    }

    /// The host's save request comes on its own, as a pause does (`SendCommunicationsTick`
    /// sends the waited message before the tick): heard whole once the game has started, so the
    /// caller saves and answers; ignored before; a request that does not read is an error.
    #[test]
    fn a_save_request_on_its_own_is_heard() {
        let request = crate::original_save::Request {
            from_slot: FROM_HOST,
            load: false,
            quiet: 1,
            clock: 77,
            wait_id: 3,
            autosave: false,
            word_10: 41,
            name: b"Dusk.ees",
        };
        let mut message = [0u8; 64];
        let size = crate::original_save::write(&request, &mut message).unwrap() as usize;
        let mut guest = admitted();
        let mut out = Outbox::default();
        let heard = guest.receive(&message[..size], &mut out).unwrap();
        assert!(heard.save_request.is_none(), "not before the game");
        guest.started = true;
        let heard = guest.receive(&message[..size], &mut out).unwrap();
        assert_eq!(heard.save_request, Some(&message[..size]), "heard whole");
        assert_eq!(out.count, 0, "answered only once saved");
        guest.saved(3, &mut out).unwrap();
        assert_eq!(sent(&out)[0][1], crate::original_save::RESPONSE, "then the 0x9a");
        let cut = &message[..size - 3];
        assert!(guest.receive(cut, &mut Outbox::default()).is_err(), "cut short");
    }

    /// A pause request (0x39) is the bare header `NEMClientRequestPause` exports: addressed to
    /// everyone (its constructor's 0xff) from the client's slot; an unseated guest sends none.
    #[test]
    fn a_pause_request_is_a_bare_header_from_the_slot() {
        let guest = admitted();
        let mut out = Outbox::default();
        assert!(guest.request_pause(&mut out));
        assert_eq!(sent(&out), [bytes("0039ff01")], "0x39 for everyone from slot 1");
        let mut out = Outbox::default();
        assert!(!Guest::new(neoee(b"Probe")).request_pause(&mut out), "not seated");
        assert_eq!(out.count, 0, "nothing sent");
    }

    /// Losing the host: the 0x6a's seat the host (0xfe, world player 1) and two clients (this
    /// one at slot 1 as world player 2, another at slot 2 as player 3, firewalled). The
    /// election takes the first present person not behind a firewall: this client, which then
    /// waits for one reconnection. With this client firewalled instead, it joins player 3,
    /// sends 0x37 (its game counter, its player) from no slot, drops ticks until the 0x38,
    /// adopts the 0x38's slot and tick, answers the tick before it without running it, as a
    /// NeoEE host repeats it until answered, and applies the new host's slot infos (0x7c).
    #[test]
    fn after_the_host_drops_the_election_and_the_reconnection() {
        let slots = |own_flag: &str, other_flag: &str| {
            let host = "006afffe00 01fe00 0b000000 31302e302e302e31300000";
            let own = std::format!("006afffe00 0201{own_flag} 0b000000 31302e302e302e31310000");
            let other = std::format!("006afffe00 0302{other_flag} 0b000000 31302e302e302e31320000");
            [bytes(host), bytes(&own), bytes(&other)].concat()
        };
        let mut guest = admitted();
        let mut out = Outbox::default();
        guest.receive(&tick_with(1, PRE_GAME, 3, &slots("00", "01")), &mut out).unwrap();
        assert_eq!(guest.own_player(), Some(2), "the 0x6a at its slot");
        assert_eq!(guest.address(3), Some(&b"10.0.0.12"[..]));
        let seat = Seat { human: true, slot: 2, firewalled: true, out: false };
        assert_eq!(guest.seat_of(3), Some(seat));
        assert_eq!(guest.elect(&|_| false), Some(Outcome::Host { reconnects: 1 }));
        let mut guest = admitted();
        let mut out = Outbox::default();
        guest.receive(&tick_with(1, PRE_GAME, 3, &slots("01", "00")), &mut out).unwrap();
        assert_eq!(guest.elect(&|_| false), Some(Outcome::Join { player: 3 }));
        assert_eq!(guest.seat_of(1).map(|s| s.slot), Some(0xff), "the old host is gone");
        let mut out = Outbox::default();
        assert_eq!(guest.reconnect(&mut out), Some(2));
        assert_eq!(sent(&out), [bytes("0037ffff 02000000 02000000")], "counter 2, player 2");
        let mut out = Outbox::default();
        assert!(guest.receive(&tick_with(9, 1, 0, &[]), &mut out).unwrap().tick.is_none());
        assert_eq!(out.count, 0, "nothing before the 0x38");
        let back = bytes("0038ff02 00000000 04 09000000");
        let heard = guest.receive(&back, &mut out).unwrap();
        assert_eq!(heard.reconnected, Some((4, 9)), "slot 4 from tick 9");
        let waiting = tick_with(8, PRE_GAME, 0, &[]);
        let from_slot_4 = |number| {
            let mut answer = response(2, number);
            answer[3] = 4;
            answer
        };
        for _ in 0..2 {
            let mut out = Outbox::default();
            let heard = guest.receive(&waiting, &mut out).unwrap();
            assert!(heard.tick.is_none(), "the tick before the 0x38's is not run");
            assert_eq!(sent(&out), [from_slot_4(8)], "yet answered each time, or it is dropped");
        }
        let infos = bytes("007cfffe00 0204 007cfffe00 01ff");
        let mut out = Outbox::default();
        let resumed = tick_with(9, 1, 2, &infos);
        let heard = guest.receive(&resumed, &mut out).unwrap();
        assert_eq!(heard.slot_infos, 2);
        assert_eq!(heard.tick.map(|t| t.number), Some(2), "the game counter continues");
        assert_eq!(sent(&out), [from_slot_4(9)], "from the new slot");
        let mut out = Outbox::default();
        guest.checksummed(2, 0x0403_0201, &mut out);
        let report = bytes("0032ff04 09000000 01020304");
        assert_eq!(sent(&out), [report], "its tick 2 is the new host's tick 9");
        assert_eq!(guest.seat_of(1).map(|s| s.out), Some(true), "the old host marked out");
    }
}
