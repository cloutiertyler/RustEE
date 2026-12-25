//! A puppet host for the fidelity harness (`notes/parity.md` 7): the port plays the original's
//! host so that an original client, started with `-joinbyip`, joins it, loads the game it is
//! told to, and then runs exactly the physics ticks the port grants, answering every one with
//! its checksum.
//!
//! The sequence is the original host's, as read (`notes/network_messages.md` 6):
//!
//! 1. The client's connection request (0x22) is answered by a datagram, result 1 (0x23).
//! 2. Pre-game communications ticks (PT count 0xff) carry the join: the game options (0xa9),
//!    the sixteen lobby blocks (0x5b), the new player's block again, and the connection
//!    response with result 0 that completes the join.
//! 3. A tick carries the start of loading (0x5d) with the seed; the client loads and answers
//!    0x5e. Ticks then carry every human's network slot (0x6a) and the main screen (0x97); the
//!    client answers 0x98.
//! 4. A tick carries the start of the game (0x2d); the client's handler makes one draw from the
//!    synchronized generator.
//! 5. Game ticks: each grants [`Config::grant`] physics ticks at [`Config::rate`], asks for the
//!    checksum, and, when asked ([`Puppet::request_dump`]), for the out-of-sync dump.
//!
//! One tick is outstanding at a time: the next goes only once the client has acknowledged the
//! last (0x27), so no tick is ever overtaken and the client's counter stays equal to the
//! ticks' numbers. Everything the client sends of its own (inputs on its 0x27, statistics) is
//! dropped, so nothing from its wall clock enters its simulation.
//!
//! Pure: time passes as an argument, datagrams come in opened and go out unsealed (byte 0
//! zero) through an [`Outbox`]; the sockets and the cipher are the caller's.

use crate::original_engine::{self as engine, Engine, FROM_HOST, Route};
use crate::original_game;
use crate::original_lobby::{self as lobby, GameOptions, Lobby, PlayerInformation};

/// The longest datagram either side reads (the client's receive buffer).
pub const DATAGRAM_BYTES_MAX: u32 = engine::CLIENT_RECEIVE_BYTES_MAX;
/// The longest tick the original host builds (`SendCommunicationsTick`, 0x23f).
pub const TICK_BYTES_MAX: u32 = 0x23f;
/// The room the original leaves when packing inputs into a tick.
const TICK_SLACK_BYTES: u32 = 0x1c;
/// A tick's fixed fields: header, number, four bytes and the count.
const TICK_HEADER_BYTES: u32 = 13;
/// Inputs waiting for a tick, in bytes.
pub const QUEUE_BYTES: u32 = 2048;
/// Datagrams one call may write.
pub const OUTBOX_DATAGRAMS: u32 = 2;
/// The PT count of a pre-game tick.
pub const PRE_GAME: u8 = 0xff;
/// The network slot the puppet gives its one client, and the client's lobby block. The host
/// is block 0 at network slot 0xfe.
pub const CLIENT_SLOT: u8 = 1;
pub const CLIENT_BLOCK: u8 = 1;
/// A 0x5e player byte that names no player.
const NO_PLAYER: u8 = 0xff;
/// The longest name and version kept from a request.
const NAME_BYTES_MAX: u32 = 64;
const VERSION_BYTES_MAX: u32 = engine::TEXT_BYTES_MAX;

const _: () = assert!(TICK_BYTES_MAX < DATAGRAM_BYTES_MAX);
const _: () = assert!(QUEUE_BYTES > 2 * TICK_BYTES_MAX, "a join's burst fits");

/// Datagrams to send, unsealed, in order.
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

    /// Room for one more datagram, to be filled and then [`Outbox::commit`]ted.
    pub(crate) fn next(&mut self) -> &mut [u8] {
        assert!(self.count < OUTBOX_DATAGRAMS, "a call writes at most two datagrams");
        let at = crate::index(self.count);
        assert_eq!(self.lengths[at], 0, "an unused entry");
        &mut self.datagrams[at]
    }

    pub(crate) fn commit(&mut self, length: u32) {
        assert!(length >= engine::HEADER_BYTES, "a datagram holds a header");
        assert!(length <= DATAGRAM_BYTES_MAX, "within a datagram");
        self.lengths[crate::index(self.count)] = length;
        self.count += 1;
    }

    /// Writes a copy of `bytes`.
    pub(crate) fn push(&mut self, bytes: &[u8]) {
        let length = u32::try_from(bytes.len()).expect("a datagram");
        assert!(length <= DATAGRAM_BYTES_MAX, "within a datagram");
        self.next()[..bytes.len()].copy_from_slice(bytes);
        self.commit(length);
        assert!(self.count <= OUTBOX_DATAGRAMS, "within the outbox");
    }
}

/// The game the puppet starts, and how it paces it.
#[derive(Clone, Copy, Debug)]
pub struct Config<'a> {
    /// The options sent in 0xa9: the game type and the scenario's file name, and the speed
    /// setting the rate assumes.
    pub options: GameOptions<'a>,
    /// The synchronized generator's seed (0x5d).
    pub seed: u32,
    /// Block 0's name, the host's player.
    pub host_name: &'a [u8],
    /// The host's address as text (its 0x6a).
    pub host_address: &'a [u8],
    /// Physics ticks per second in each game tick: 20 at speed setting 0 makes a tick 50 ms.
    pub rate: u8,
    /// Physics ticks each game tick grants.
    pub grant: u8,
    /// Physics ticks to grant in all; the puppet stops after them.
    pub ticks_max: u32,
    /// The number of the first communications tick (the 0x23 tells the client).
    pub first_number: u32,
    /// Waits, in milliseconds: before sending an unacknowledged tick again, between two
    /// ticks, for a checksum after its tick's acknowledgement, and between keep-alive ticks.
    pub resend_ms: u32,
    pub interval_ms: u32,
    pub checksum_wait_ms: u32,
    pub keepalive_ms: u32,
    /// How long the client sits in the lobby, once its join is complete and acknowledged,
    /// before the start of loading. An original host waits there for its player to press
    /// Start; the client meanwhile builds its lobby screen (form 0x1a) from the options and
    /// blocks it was sent, so the start must not overtake that.
    pub lobby_ms: u32,
}

/// What a call observed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Nothing,
    /// A client asked to join and was admitted.
    Joined,
    /// The client finished loading (0x5e).
    Loaded,
    /// The client acknowledged the start of the game: game ticks follow.
    Started,
    /// The client's checksum of the state after `tick` physics ticks (`number` is the
    /// communications tick it answers).
    Checksum {
        tick: u32,
        number: u32,
        value: u32,
    },
    /// No checksum came for the state after `tick` physics ticks.
    Missing {
        tick: u32,
    },
    /// The client wrote its dump of the state after `tick` physics ticks.
    Dumped {
        tick: u32,
    },
    /// Every tick granted and answered.
    Done,
    /// The client said it is leaving.
    Left,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A datagram that is not a message the client sends.
    Message(engine::Error),
    /// A join after the game was set up.
    Late,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Listening,
    Lobby,
    Loading,
    MainScreen,
    Starting,
    Playing,
    Done,
}

/// The tick last sent, kept until acknowledged.
#[derive(Clone, Copy, Debug)]
struct Sent {
    bytes: [u8; DATAGRAM_BYTES_MAX as usize],
    length: u32,
    number: u32,
    acknowledged: bool,
    /// Physics ticks run before it, when it is a game tick.
    tick: Option<u32>,
    checksum: bool,
    dump: bool,
    waited_ms: u32,
}

/// The puppet host.
#[derive(Clone, Debug)]
pub struct Puppet<'a> {
    config: Config<'a>,
    phase: Phase,
    clock_ms: u32,
    since_sent_ms: u32,
    next_number: u32,
    sent: Option<Sent>,
    /// Where the 0x2d went: game ticks follow its acknowledgement.
    start_number: Option<u32>,
    /// Physics ticks granted so far.
    granted: u32,
    dump_next: bool,
    queue: [u8; QUEUE_BYTES as usize],
    queued: u32,
    name: [u8; NAME_BYTES_MAX as usize],
    name_length: u32,
    version: [u8; VERSION_BYTES_MAX as usize],
    version_length: u32,
    /// The client's address as text, for its 0x6a.
    address: [u8; NAME_BYTES_MAX as usize],
    address_length: u32,
    /// Time spent in the lobby with the join complete and acknowledged.
    lobby_waited_ms: u32,
    /// Holding the game: ticks that grant nothing, so the client stays connected and still.
    holding: bool,
}

impl<'a> Puppet<'a> {
    pub fn new(config: Config<'a>) -> Puppet<'a> {
        assert!(config.rate > 0, "a rate of 0 divides by zero in the client");
        assert!(config.grant > 0 && config.grant < PRE_GAME, "a game tick grants ticks");
        assert!(config.first_number > 0, "the client's counter starts one below");
        let puppet = Puppet {
            config,
            phase: Phase::Listening,
            clock_ms: 0,
            since_sent_ms: 0,
            next_number: config.first_number,
            sent: None,
            start_number: None,
            granted: 0,
            dump_next: false,
            queue: [0; QUEUE_BYTES as usize],
            queued: 0,
            name: [0; NAME_BYTES_MAX as usize],
            name_length: 0,
            version: [0; VERSION_BYTES_MAX as usize],
            version_length: 0,
            address: [0; NAME_BYTES_MAX as usize],
            address_length: 0,
            lobby_waited_ms: 0,
            holding: false,
        };
        assert_eq!(puppet.phase, Phase::Listening, "waiting for a client");
        assert_eq!(puppet.queued, 0, "nothing queued");
        puppet
    }

    /// Physics ticks granted so far.
    pub fn granted(&self) -> u32 {
        assert!(self.granted <= self.config.ticks_max, "never past the end");
        assert!(self.phase == Phase::Playing || self.phase == Phase::Done || self.granted == 0);
        self.granted
    }

    /// Whether every tick was granted and answered.
    pub fn done(&self) -> bool {
        let done = self.phase == Phase::Done;
        assert!(!done || self.granted == self.config.ticks_max, "done only at the end");
        assert!(!done || self.sent.is_none_or(|s| s.acknowledged), "nothing outstanding");
        done
    }

    /// Asks for the out-of-sync dump in the next game tick, instead of its checksum.
    pub fn request_dump(&mut self) {
        self.dump_next = true;
        assert!(self.dump_next, "the next game tick dumps");
        assert!(self.phase != Phase::Done || self.granted == self.config.ticks_max);
    }

    /// Holds the game where it stands: from now on every game tick grants no physics tick and
    /// asks for no checksum, one each keep-alive period, so the client neither advances nor
    /// takes the host for gone (it migrates the host after 25 s of silence,
    /// `notes/neoee.md`).
    pub fn hold(&mut self) {
        self.holding = true;
        assert!(self.holding, "held");
        assert!(self.granted <= self.config.ticks_max, "never past the end");
    }

    /// Takes an opened datagram from the client.
    pub fn receive(
        &mut self,
        datagram: &[u8],
        address: &[u8],
        out: &mut Outbox,
    ) -> Result<Event, Error> {
        let kind = *datagram.get(1).ok_or(Error::Message(engine::Error::Truncated))?;
        let before = self.phase;
        let event = if kind < 0x41 {
            let (_, message) = engine::decode(datagram).map_err(Error::Message)?;
            self.engine_message(&message, address, out)?
        } else {
            match lobby::decode(datagram) {
                Ok((_, message)) => self.lobby_message(&message),
                // The client's other game messages are its own inputs: dropped.
                Err(engine::Error::Kind) => Event::Nothing,
                Err(error) => return Err(Error::Message(error)),
            }
        };
        let pumped = self.pump(out);
        let event = if event == Event::Nothing { pumped } else { event };
        assert!(self.phase as u8 >= before as u8, "the phases only move forward");
        assert!(out.count <= OUTBOX_DATAGRAMS, "within the outbox");
        Ok(event)
    }

    /// Lets `elapsed_ms` pass: resends, keep-alives, the next tick, a missing checksum.
    pub fn elapse(&mut self, elapsed_ms: u32, out: &mut Outbox) -> Event {
        self.clock_ms = self.clock_ms.wrapping_add(elapsed_ms);
        self.since_sent_ms = self.since_sent_ms.saturating_add(elapsed_ms);
        if self.phase == Phase::Lobby
            && self.queued == 0
            && self.sent.is_none_or(|s| s.acknowledged)
        {
            self.lobby_waited_ms = self.lobby_waited_ms.saturating_add(elapsed_ms);
        }
        let mut event = Event::Nothing;
        if let Some(sent) = self.sent.as_mut() {
            sent.waited_ms = sent.waited_ms.saturating_add(elapsed_ms);
            if !sent.acknowledged && sent.waited_ms >= self.config.resend_ms {
                sent.waited_ms = 0;
                out.push(&sent.bytes[..crate::index(sent.length)]);
            } else if sent.acknowledged
                && sent.checksum
                && !sent.dump
                && sent.waited_ms >= self.config.checksum_wait_ms
            {
                sent.checksum = false;
                event = Event::Missing { tick: sent.tick.expect("a game tick asks") };
            }
        }
        let pumped = self.pump(out);
        let event = if event == Event::Nothing { pumped } else { event };
        assert!(out.count <= OUTBOX_DATAGRAMS, "within the outbox");
        assert!(self.sent.is_none_or(|s| s.length <= TICK_BYTES_MAX), "a tick fits");
        event
    }

    fn engine_message(
        &mut self,
        message: &Engine<'_>,
        address: &[u8],
        out: &mut Outbox,
    ) -> Result<Event, Error> {
        let event = match *message {
            Engine::ConnectionRequest { version, player, .. } => {
                self.admit(version, player, address, out)?
            }
            Engine::TickResponse { number, .. } => self.acknowledge(number),
            Engine::WorldChecksumResponse { first, second } => self.checksum(first, second),
            Engine::Disconnection { .. } => Event::Left,
            _ => Event::Nothing,
        };
        assert!(out.count <= OUTBOX_DATAGRAMS, "within the outbox");
        assert!(self.phase != Phase::Listening || event == Event::Nothing || event == Event::Left);
        Ok(event)
    }

    /// The join: the response datagram and, the first time, the join's inputs.
    fn admit(
        &mut self,
        version: &[u8],
        player: &[u8],
        address: &[u8],
        out: &mut Outbox,
    ) -> Result<Event, Error> {
        match self.phase {
            Phase::Listening => {}
            // The client's retry crossed the response: answer it again.
            Phase::Lobby => {
                self.respond(out);
                return Ok(Event::Nothing);
            }
            _ => return Err(Error::Late),
        }
        let name = &player[..player.len().min(crate::index(NAME_BYTES_MAX))];
        self.name[..name.len()].copy_from_slice(name);
        self.name_length = u32::try_from(name.len()).expect("short");
        let version = &version[..version.len().min(crate::index(VERSION_BYTES_MAX))];
        self.version[..version.len()].copy_from_slice(version);
        self.version_length = u32::try_from(version.len()).expect("short");
        let address = &address[..address.len().min(crate::index(NAME_BYTES_MAX))];
        self.address[..address.len()].copy_from_slice(address);
        self.address_length = u32::try_from(address.len()).expect("short");
        self.respond(out);
        self.queue_join();
        self.phase = Phase::Lobby;
        assert!(self.queued > 0, "the join's inputs wait for ticks");
        assert_eq!(out.count, 1, "the response went at once");
        Ok(Event::Joined)
    }

    /// The accepted response (0x23, result 1): the client's slot, its block and the tick it
    /// starts at, with the client's own version echoed, since the client does not compare it.
    fn respond(&mut self, out: &mut Outbox) {
        let response = Engine::ConnectionResponse {
            result: crate::original_join::ACCEPTED,
            unread: CLIENT_BLOCK,
            slot: CLIENT_SLOT,
            tick: self.config.first_number,
            version: &self.version[..crate::index(self.version_length)],
        };
        let route = Route { for_slot: engine::EVERYONE, from_slot: FROM_HOST };
        let length = engine::encode(route, &response, out.next()).expect("a short response");
        out.commit(length);
        assert!(length > engine::HEADER_BYTES, "a body");
        assert!(out.count >= 1, "written");
    }

    /// The join's inputs, all for the client: the options, the sixteen blocks, the new block
    /// again, and the response with result 0 that completes the join.
    fn queue_join(&mut self) {
        let to_client = Route { for_slot: CLIENT_SLOT, from_slot: FROM_HOST };
        self.queue_lobby(to_client, &Lobby::GameOptions(self.config.options));
        for index in 0..lobby::BLOCKS {
            self.queue_block(to_client, index);
        }
        self.queue_block(to_client, CLIENT_BLOCK);
        let complete = Engine::ConnectionResponse {
            result: 0,
            unread: CLIENT_BLOCK,
            slot: CLIENT_SLOT,
            tick: self.config.first_number,
            version: &self.version[..crate::index(self.version_length)],
        };
        let mut bytes = [0u8; DATAGRAM_BYTES_MAX as usize];
        let length = engine::encode(to_client, &complete, &mut bytes).expect("a short message");
        self.enqueue(&bytes[..crate::index(length)]);
        assert!(self.queued > 0, "queued");
        assert!(self.queued <= QUEUE_BYTES, "within the queue");
    }

    /// Lobby block `index`: the client's, the only human, and the rest closed. The puppet
    /// host plays no player: `CreateGame` (0052599b, 00525fe1..00526016) gives each human
    /// block the next world player, so a human block for the host needs a second scenario
    /// player, which a one-player scenario lacks (a null player, the fault of neoee-3 and 4).
    fn block(&self, index: u8) -> PlayerInformation<'_> {
        assert!(index < lobby::BLOCKS, "one of sixteen");
        let (kind, name) = match index {
            CLIENT_BLOCK => (lobby::BLOCK_HUMAN, &self.name[..crate::index(self.name_length)]),
            _ => (lobby::BLOCK_CLOSED, &b""[..]),
        };
        let block = PlayerInformation {
            index: u32::from(index),
            kind,
            saved_kind: kind,
            name,
            unread: 0,
            colour: u32::from(index),
            team: 0,
            citizens: 0,
            // Block `+0x35`. A WON-mode host (every 1.13 join: `EEAJoinOrHostAGame::Execute`
            // sets `DAT_00918c24`) sets it to 1 for the joining player (004c26ff); the room's
            // hand-over clears it on occupied blocks (0067d57f).
            ready: u8::from(index == CLIENT_BLOCK),
            // Block `+0x34`, "mine": the receiver recomputes it (004b0cbe), and the puppet
            // host has no block of its own.
            local: 0,
            // Block `+0x36`: 1 on a free block, cleared on an occupied one (0067d57f).
            // `CreateGame` (0052599b, 00525fe1..00526016) gives each human block the next
            // world player, skipping blocks whose `+0x36` is set: a human block left at 1
            // walks past the sixteenth player to a null one and faults (neoee-3).
            last: u8::from(kind != lobby::BLOCK_HUMAN),
        };
        assert_eq!(block.kind == lobby::BLOCK_HUMAN, index == CLIENT_BLOCK, "one human");
        assert!(block.name.len() <= crate::index(NAME_BYTES_MAX), "a short name");
        block
    }

    /// Queues lobby block `index` for `route`.
    fn queue_block(&mut self, route: Route, index: u8) {
        let mut bytes = [0u8; DATAGRAM_BYTES_MAX as usize];
        let block = Lobby::PlayerInformation(self.block(index));
        let length = lobby::encode(route, &block, &mut bytes).expect("a block fits");
        self.enqueue(&bytes[..crate::index(length)]);
        assert!(length > original_game::HEADER_BYTES, "a body");
        assert!(self.queued >= length, "queued");
    }

    fn queue_lobby(&mut self, route: Route, message: &Lobby<'_>) {
        let mut bytes = [0u8; DATAGRAM_BYTES_MAX as usize];
        let length = lobby::encode(route, message, &mut bytes).expect("a lobby message fits");
        assert!(length < TICK_BYTES_MAX - TICK_HEADER_BYTES, "fits a tick alone");
        self.enqueue(&bytes[..crate::index(length)]);
        assert!(self.queued >= length, "queued");
    }

    fn enqueue(&mut self, message: &[u8]) {
        let length = u32::try_from(message.len()).expect("a message");
        let end = self.queued + length;
        assert!(end <= QUEUE_BYTES, "the sequence's inputs fit the queue");
        assert_eq!(original_game::size(message), Ok(length), "one whole input");
        self.queue[crate::index(self.queued)..crate::index(end)].copy_from_slice(message);
        self.queued = end;
    }

    /// The client's lobby and start answers move the sequence on; anything else is dropped.
    fn lobby_message(&mut self, message: &Lobby<'_>) -> Event {
        let everyone = Route { for_slot: engine::EVERYONE, from_slot: FROM_HOST };
        let event = match (*message, self.phase) {
            (Lobby::StartLoadingResponse { player, .. }, Phase::Loading) => {
                // A 0x6a names a world player (`DAT_00918374[index]`, numbered from 1; 0 is
                // nature), not a lobby block: the original's sender (004c483a) walks players
                // 1.. and the client's handler (004b0cbe) indexes the players with it. The
                // client's 0x5e says which player it loaded as. The puppet host plays no
                // player ([`Puppet::block`]), so it sends no 0x6a of its own.
                let client_player = if player == 0 || player == NO_PLAYER { 1 } else { player };
                let mut address = [0u8; NAME_BYTES_MAX as usize];
                let length = crate::index(self.address_length);
                address[..length].copy_from_slice(&self.address[..length]);
                let client = Lobby::PlayerSlot {
                    index: client_player,
                    slot: CLIENT_SLOT,
                    flag: 0,
                    address: &address[..length],
                };
                self.queue_lobby(everyone, &client);
                self.queue_lobby(everyone, &Lobby::LoadMainScreen { mode: 0 });
                self.phase = Phase::MainScreen;
                Event::Loaded
            }
            (Lobby::LoadMainScreenResponse { .. }, Phase::MainScreen) => {
                let start = Engine::StartGame { value: self.clock_ms };
                let mut bytes = [0u8; 16];
                let length = engine::encode(everyone, &start, &mut bytes).expect("short");
                self.enqueue(&bytes[..crate::index(length)]);
                self.phase = Phase::Starting;
                Event::Nothing
            }
            _ => Event::Nothing,
        };
        assert!(self.queued <= QUEUE_BYTES, "within the queue");
        assert!(event == Event::Nothing || self.phase == Phase::MainScreen, "loaded moves on");
        event
    }

    /// The client acknowledged tick `number`.
    fn acknowledge(&mut self, number: u32) -> Event {
        let Some(sent) = self.sent.as_mut() else { return Event::Nothing };
        if sent.number != number || sent.acknowledged {
            return Event::Nothing;
        }
        sent.acknowledged = true;
        sent.waited_ms = 0;
        let (tick, dump, number) = (sent.tick, sent.dump, sent.number);
        let mut event = Event::Nothing;
        if self.phase == Phase::Starting && self.start_number == Some(number) {
            self.phase = Phase::Playing;
            event = Event::Started;
        } else if let (Some(tick), true) = (tick, dump) {
            event = Event::Dumped { tick };
        }
        assert!(self.sent.is_some_and(|s| s.acknowledged), "acknowledged");
        assert!(event != Event::Started || self.phase == Phase::Playing, "the game runs");
        event
    }

    /// The client's checksum for tick `number`.
    fn checksum(&mut self, number: u32, value: u32) -> Event {
        let Some(sent) = self.sent.as_mut() else { return Event::Nothing };
        if sent.number != number || !sent.checksum {
            return Event::Nothing;
        }
        let Some(tick) = sent.tick else { return Event::Nothing };
        sent.checksum = false;
        // A checksum can overtake its tick's acknowledgement; it acknowledges it too.
        sent.acknowledged = true;
        assert!(tick < self.config.ticks_max, "a granted tick's state");
        assert!(!sent.checksum, "answered once");
        Event::Checksum { tick, number, value }
    }

    /// Sends the next tick when the last is answered and the interval has passed.
    fn pump(&mut self, out: &mut Outbox) -> Event {
        let answered = self.sent.is_none_or(|s| s.acknowledged && (!s.checksum || s.dump));
        if !answered || self.since_sent_ms < self.config.interval_ms || out.count >= 2 {
            return Event::Nothing;
        }
        if self.holding && matches!(self.phase, Phase::Playing | Phase::Done) {
            if self.since_sent_ms >= self.config.keepalive_ms {
                self.send_tick(0, false, false, None, out);
            }
            return Event::Nothing;
        }
        match self.phase {
            Phase::Listening | Phase::Done => Event::Nothing,
            Phase::Playing if self.granted >= self.config.ticks_max => {
                self.phase = Phase::Done;
                Event::Done
            }
            Phase::Playing => {
                self.send_game_tick(out);
                Event::Nothing
            }
            _ => {
                self.pre_game(out);
                Event::Nothing
            }
        }
    }

    /// A pre-game tick with the queued inputs, or a keep-alive; when the join's inputs are
    /// all through, the start of loading.
    fn pre_game(&mut self, out: &mut Outbox) {
        if self.queued == 0
            && self.phase == Phase::Lobby
            && self.lobby_waited_ms >= self.config.lobby_ms
        {
            let start = Lobby::StartLoading { players: 1, seed: self.config.seed };
            let everyone = Route { for_slot: engine::EVERYONE, from_slot: FROM_HOST };
            self.queue_lobby(everyone, &start);
            self.phase = Phase::Loading;
        }
        if self.queued == 0 && self.since_sent_ms < self.config.keepalive_ms {
            return;
        }
        let starting = self.phase == Phase::Starting;
        self.send_tick(PRE_GAME, false, false, None, out);
        if starting && self.queued == 0 && self.start_number.is_none() {
            self.start_number = self.sent.map(|s| s.number);
        }
        assert!(self.sent.is_some(), "a tick went");
        assert!(self.phase != Phase::Lobby || self.queued > 0 || self.sent.is_some());
    }

    fn send_game_tick(&mut self, out: &mut Outbox) {
        let tick = self.granted;
        let grant =
            self.config.grant.min(u8::try_from(self.config.ticks_max - tick).unwrap_or(255));
        let dump = self.dump_next;
        self.dump_next = false;
        self.send_tick(grant, true, dump, Some(tick), out);
        self.granted += u32::from(grant);
        assert!(self.granted <= self.config.ticks_max, "never past the end");
        assert!(grant > 0, "a game tick grants");
    }

    /// Packs queued inputs into the next tick, as the original does (each input while the
    /// tick, it and the slack fit 0x23f bytes), sends it and keeps it until acknowledged.
    fn send_tick(
        &mut self,
        ticks: u8,
        checksum: bool,
        dump: bool,
        tick: Option<u32>,
        out: &mut Outbox,
    ) {
        let mut taken = 0u32;
        let mut count = 0u8;
        while taken < self.queued && count < u8::MAX {
            let rest = &self.queue[crate::index(taken)..crate::index(self.queued)];
            let size = original_game::size(rest).expect("queued whole inputs");
            if TICK_HEADER_BYTES + taken + size + TICK_SLACK_BYTES > TICK_BYTES_MAX {
                break;
            }
            taken += size;
            count += 1;
        }
        let message = Engine::Tick {
            number: self.next_number,
            ticks,
            unread: self.config.rate,
            checksum,
            dump,
            count,
            messages: &self.queue[..crate::index(taken)],
        };
        let route = Route { for_slot: engine::EVERYONE, from_slot: FROM_HOST };
        let mut bytes = [0u8; DATAGRAM_BYTES_MAX as usize];
        let length = engine::encode(route, &message, &mut bytes).expect("a tick fits");
        self.queue.copy_within(crate::index(taken)..crate::index(self.queued), 0);
        self.queued -= taken;
        out.push(&bytes[..crate::index(length)]);
        self.sent = Some(Sent {
            bytes,
            length,
            number: self.next_number,
            acknowledged: false,
            tick,
            checksum: checksum && !dump,
            dump,
            waited_ms: 0,
        });
        self.next_number += 1;
        self.since_sent_ms = 0;
        assert!(length <= TICK_BYTES_MAX, "within the original's bound");
        assert!(count > 0 || taken == 0, "inputs or none");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::original_client::Synthetic;
    use std::vec::Vec;

    const OPTIONS: GameOptions<'static> = GameOptions {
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

    pub(crate) fn config(ticks_max: u32) -> Config<'static> {
        Config {
            options: OPTIONS,
            seed: 77,
            host_name: b"Port",
            host_address: b"10.0.0.1",
            rate: 20,
            grant: 1,
            ticks_max,
            first_number: 5,
            resend_ms: 1000,
            interval_ms: 0,
            checksum_wait_ms: 3000,
            keepalive_ms: 1000,
            lobby_ms: 0,
        }
    }

    /// A stand-in world: a counter of ticks run and a draw counter, summed as a checksum.
    #[derive(Default)]
    struct Stand {
        ticks: u32,
        draws: u32,
        loaded: Option<u32>,
    }

    impl Stand {
        fn checksum(&self) -> u32 {
            self.loaded.unwrap_or(0) + 1000 * self.draws + self.ticks
        }
    }

    /// Delivers every datagram in `out` to the client, optionally dropping the first, and
    /// returns the client's answers; the stand-in world runs what the client is asked to.
    fn to_client(client: &mut Synthetic<'_>, stand: &mut Stand, out: &Outbox) -> Vec<Vec<u8>> {
        let mut answers = Vec::new();
        for datagram in out.iter() {
            let mut back = Outbox::default();
            let heard = client.receive(datagram, &mut back).unwrap();
            for answer in back.iter() {
                answers.push(answer.to_vec());
            }
            let mut extra = Outbox::default();
            if let Some((players, seed)) = heard.load {
                assert_eq!(players, 1, "one human, the client");
                stand.loaded = Some(seed);
                client.loaded(2, &mut extra);
            }
            if heard.start {
                stand.draws += 1;
            }
            if let Some(tick) = heard.tick {
                if tick.checksum {
                    client.checksummed(tick.number, stand.checksum(), &mut extra);
                }
                stand.ticks += u32::from(tick.ticks);
                assert_eq!(tick.rate, 20, "the rate of 50 ms ticks");
            }
            answers.extend(extra.iter().map(<[u8]>::to_vec));
        }
        answers
    }

    /// Runs the puppet against the synthetic client until done, dropping every `drop_every`th
    /// datagram from the host; returns every checksum event.
    fn run(ticks_max: u32, drop_every: u32) -> Vec<Event> {
        let mut puppet = Puppet::new(config(ticks_max));
        let mut client = Synthetic::new(b"Probe", b"1.13.0042", 42);
        let mut stand = Stand::default();
        let mut inbox: Vec<Vec<u8>> = Vec::new();
        let mut first = Outbox::default();
        client.connect(&mut first);
        inbox.extend(first.iter().map(<[u8]>::to_vec));
        let (mut events, mut sent) = (Vec::new(), 0u32);
        for _ in 0..20_000 {
            let mut out = Outbox::default();
            let event = match inbox.pop() {
                Some(datagram) => puppet.receive(&datagram, b"10.0.0.2", &mut out).unwrap(),
                None => puppet.elapse(250, &mut out),
            };
            if matches!(event, Event::Checksum { .. } | Event::Missing { .. }) {
                events.push(event);
            }
            if puppet.done() {
                return events;
            }
            let mut kept = Outbox::default();
            for datagram in out.iter() {
                sent += 1;
                if drop_every == 0 || sent % drop_every != 0 {
                    kept.push(datagram);
                }
            }
            inbox.extend(to_client(&mut client, &mut stand, &kept));
        }
        panic!("the puppet never finished: {events:?}");
    }

    /// The puppet admits the synthetic client, runs the lobby and the start, then grants one
    /// tick per communications tick and collects a checksum for the state after every tick:
    /// the seed, the start's one draw and the ticks run, in order.
    #[test]
    fn the_puppet_drives_a_synthetic_client_tick_by_tick() {
        let events = run(30, 0);
        assert_eq!(events.len(), 30, "{events:?}");
        for (k, event) in events.iter().enumerate() {
            let k = u32::try_from(k).unwrap();
            let Event::Checksum { tick, value, .. } = *event else { panic!("{event:?}") };
            assert_eq!(tick, k, "in tick order");
            assert_eq!(value, 77 + 1000 + k, "the seed, one draw and the ticks before it");
        }
    }

    /// Lost datagrams are made good by resending the outstanding tick: the client answers a
    /// repeat with its cached response, and every checksum still arrives once, in order.
    #[test]
    fn lost_datagrams_are_resent() {
        let events = run(25, 3);
        let ticks: Vec<u32> = events
            .iter()
            .map(|e| match *e {
                Event::Checksum { tick, .. } | Event::Missing { tick } => tick,
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(ticks, (0..25).collect::<Vec<u32>>(), "{events:?}");
    }

    /// A dump request makes the next game tick ask for the dump, which the client answers
    /// with no checksum.
    #[test]
    fn a_dump_replaces_a_checksum() {
        let mut puppet = Puppet::new(config(3));
        puppet.request_dump();
        let mut out = Outbox::default();
        puppet.phase = Phase::Playing;
        assert_eq!(puppet.elapse(0, &mut out), Event::Nothing);
        let (_, message) = engine::decode(out.iter().next().unwrap()).unwrap();
        assert!(matches!(message, Engine::Tick { dump: true, checksum: true, ticks: 1, .. }));
        let mut ack = [0u8; 16];
        let response =
            Engine::TickResponse { first: 5, number: 5, second: 1, count: 0, messages: &[] };
        let length =
            engine::encode(Route { for_slot: FROM_HOST, from_slot: 1 }, &response, &mut ack);
        let mut out = Outbox::default();
        let event = puppet.receive(&ack[..length.unwrap() as usize], b"", &mut out).unwrap();
        assert_eq!(event, Event::Dumped { tick: 0 });
        assert_eq!(out.count, 1, "the next tick goes at once");
    }

    /// The 0x6a after loading names world players as the original's reader indexes them
    /// (`DAT_00918374[byte 5]`, 004b0cbe): the client's own player from its 0x5e (byte 6),
    /// never player 0, which is nature; the puppet host plays no player and sends none of its
    /// own. Bytes: header, the game's zero, player, network slot, flag, then the address.
    #[test]
    fn player_slots_name_world_players() {
        let mut puppet = Puppet::new(config(3));
        puppet.phase = Phase::Loading;
        let loaded = [0, 0x5e, 0xfe, CLIENT_SLOT, 0, CLIENT_SLOT, 2, 0];
        let mut out = Outbox::default();
        assert_eq!(puppet.receive(&loaded, b"", &mut out), Ok(Event::Loaded));
        // The answer pumps the next pre-game tick at once; its inputs follow 13 bytes.
        let tick = out.iter().next().expect("a tick went");
        assert_eq!(tick[1], engine::TICK, "a communications tick");
        let (client, rest) = original_game::next(&tick[13..]).unwrap();
        let (screen, _) = original_game::next(rest).unwrap();
        assert_eq!(client[..8], [0, 0x6a, 0xff, 0xfe, 0, 2, CLIENT_SLOT, 0], "the client is 2");
        assert_eq!(screen[1], lobby::LOAD_MAIN_SCREEN, "no 0x6a for the host");
    }

    /// The join's blocks as the original's `CreateGame` walks them (00525fe1): one human
    /// block, the client's, with `+0x36` clear (the third of the block's last three bytes) and
    /// `+0x35` set (the first, 004c26ff); every other block closed (4) with `+0x36` set, so no
    /// human block asks for a second world player.
    #[test]
    fn only_the_client_is_a_human_block() {
        let mut puppet = Puppet::new(config(3));
        puppet.name[..5].copy_from_slice(b"Probe");
        puppet.name_length = 5;
        let mut bytes = [0u8; 128];
        for index in 0..lobby::BLOCKS {
            let block = Lobby::PlayerInformation(puppet.block(index));
            let route = Route { for_slot: CLIENT_SLOT, from_slot: FROM_HOST };
            let length = lobby::encode(route, &block, &mut bytes).unwrap() as usize;
            assert_eq!(bytes[9], if index == CLIENT_BLOCK { 1 } else { 4 }, "kind");
            let tail = &bytes[length - 3..length];
            let expected = if index == CLIENT_BLOCK { [1, 0, 0] } else { [0, 0, 1] };
            assert_eq!(tail, expected, "block {index}: +0x35, +0x34, +0x36");
        }
    }

    mod fuzz_inputs;
}
