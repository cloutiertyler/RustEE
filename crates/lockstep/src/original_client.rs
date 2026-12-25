//! A synthetic original client: the original client's side of joining by address and playing,
//! as read from the code (`notes/network_messages.md` 6), for testing the puppet host
//! (`original_host`) without the original. It is a test double, not a port of the client's
//! interface: it admits what the original admits and answers what the original answers.
//!
//! - It sends the connection request (0x22) and takes a 0x23 with result 1: its network slot,
//!   its lobby block and the tick it starts at (its counter goes one below it).
//! - It accepts a tick numbered above the last it accepted, answers every tick with 0x27, and
//!   answers a tick it already accepted with the same 0x27 again.
//! - A pre-game tick (PT count 0xff) counts one, and its inputs for everyone or for this
//!   client run at once: 0x5d asks the caller to load ([`Heard::load`]), and the caller's
//!   [`Synthetic::loaded`] sends 0x5e; 0x97 sends 0x98; 0x2d starts the game, whose handler
//!   draws once from the synchronized generator ([`Heard::start`]).
//! - A game tick (any other PT count) asks the caller to checksum the state it holds, before
//!   the tick's physics ticks, when the tick asks for one and does not ask for the dump; the
//!   checksum goes as 0x32 with the counter before the tick counted.
//!
//! Pure, like the host: datagrams in opened, out unsealed through an [`Outbox`].

use crate::original_engine::{self as engine, EVERYONE, Engine, FROM_HOST, Route};
use crate::original_game;
use crate::original_host::{Outbox, PRE_GAME};
use crate::original_lobby::{self as lobby, Lobby};

/// What the client's counter holds before it is admitted: every tick is dropped.
const NOT_JOINED: u32 = 0xffff_fffe;

/// A game tick, for the caller to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tick {
    /// The client's counter before this tick, which its 0x32 carries.
    pub number: u32,
    pub ticks: u8,
    pub rate: u8,
    /// Whether to send a checksum ([`Synthetic::checksummed`]) of the state before the ticks.
    pub checksum: bool,
    pub dump: bool,
}

/// What a datagram asked of the caller.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    /// Admitted (0x23, result 1).
    pub joined: bool,
    /// Load the game: the human players and the seed (0x5d).
    pub load: Option<(u8, u32)>,
    /// The host moved on to the game screen (0x97), so it has every 0x5e: a client that says
    /// it loaded again until then (`original_guest::LOADED_RESEND_MS`) stops.
    pub main_screen: bool,
    /// The game started (0x2d): make the start's draw.
    pub start: bool,
    /// Run a game tick.
    pub tick: Option<Tick>,
    /// Save the game (0x64), once the ticks granted before have run; the answer went out.
    pub save: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Message(engine::Error),
    Inputs(original_game::Error),
}

/// The synthetic client.
#[derive(Clone, Debug)]
pub struct Synthetic<'a> {
    name: &'a [u8],
    version: &'a [u8],
    content: u32,
    slot: u8,
    block: u8,
    /// The last tick number accepted (the engine's counter).
    accepted: u32,
    /// Ticks the game has counted (`NumberOfCTsProcessedInPhysics`).
    counted: u32,
    /// The last response, sent again for a repeated tick.
    response: [u8; 16],
    response_length: u32,
}

impl<'a> Synthetic<'a> {
    pub fn new(name: &'a [u8], version: &'a [u8], content: u32) -> Synthetic<'a> {
        assert!(name.len() <= 64, "a short name");
        assert!(version.len() <= crate::index(engine::TEXT_BYTES_MAX), "a short version");
        Synthetic {
            name,
            version,
            content,
            slot: lobby::NO_SLOT,
            block: lobby::NO_SLOT,
            accepted: NOT_JOINED,
            counted: 0,
            response: [0; 16],
            response_length: 0,
        }
    }

    /// The connection request.
    pub fn connect(&self, out: &mut Outbox) {
        let request = Engine::ConnectionRequest {
            behind_firewall: false,
            version: self.version,
            player: self.name,
            content: self.content,
        };
        let route = Route { for_slot: EVERYONE, from_slot: 0 };
        let length = engine::encode(route, &request, out.next()).expect("a short request");
        out.commit(length);
        assert!(length > engine::HEADER_BYTES, "a body");
        assert!(out.count >= 1, "written");
    }

    /// The game loaded, as game player `player`: 0x5e.
    pub fn loaded(&self, player: u8, out: &mut Outbox) {
        let response = Lobby::StartLoadingResponse { slot: self.slot, player, unread: 0 };
        self.send_lobby(&response, out);
        assert_ne!(self.slot, lobby::NO_SLOT, "admitted before loading");
        assert!(out.count >= 1, "written");
    }

    /// The checksum of the state before game tick `number`: 0x32.
    pub fn checksummed(&self, number: u32, value: u32, out: &mut Outbox) {
        let route = Route { for_slot: FROM_HOST, from_slot: self.slot };
        let message = Engine::WorldChecksumResponse { first: number, second: value };
        let length = engine::encode(route, &message, out.next()).expect("short");
        out.commit(length);
        assert_eq!(length, 12, "header and two words");
        assert!(number < self.counted, "a tick already counted");
    }

    fn send_lobby(&self, message: &Lobby<'_>, out: &mut Outbox) {
        let route = Route { for_slot: EVERYONE, from_slot: self.slot };
        let length = lobby::encode(route, message, out.next()).expect("short");
        out.commit(length);
        assert!(length > original_game::HEADER_BYTES, "a body");
        assert!(out.count >= 1, "written");
    }

    /// Takes an opened datagram from the host.
    pub fn receive(&mut self, datagram: &[u8], out: &mut Outbox) -> Result<Heard, Error> {
        let mut heard = Heard::default();
        if let Ok(request) = crate::original_save::read(datagram) {
            // Nobody asks a client it has not admitted.
            if self.accepted != NOT_JOINED {
                let answer = crate::original_save::answer(request.wait_id, self.slot, out.next());
                out.commit(answer.expect("room for nine bytes"));
                heard.save = true;
            }
            return Ok(heard);
        }
        let (_, message) = engine::decode(datagram).map_err(Error::Message)?;
        match message {
            Engine::ConnectionResponse { result, unread, slot, tick, .. } => {
                if result == crate::original_join::ACCEPTED && self.accepted == NOT_JOINED {
                    self.slot = slot;
                    self.block = unread;
                    self.accepted = tick.wrapping_sub(1);
                    self.counted = tick;
                    heard.joined = true;
                }
            }
            Engine::Tick { number, ticks, unread, checksum, dump, count, messages } => {
                if self.accepted == NOT_JOINED {
                    return Ok(heard);
                }
                if number <= self.accepted && self.accepted != u32::MAX {
                    // A tick older than the admission has no answer to repeat yet.
                    if self.response_length > 0 {
                        out.push(&self.response[..crate::index(self.response_length)]);
                    }
                    return Ok(heard);
                }
                self.accepted = number;
                let tick = Tick { number: self.counted, ticks, rate: unread, checksum, dump };
                self.counted += 1;
                if ticks == PRE_GAME {
                    self.run_inputs(messages, count, &mut heard, out)?;
                } else {
                    heard.tick = Some(Tick { checksum: checksum && !dump, ..tick });
                }
                self.respond(number, out);
            }
            _ => {}
        }
        assert!(out.count <= crate::original_host::OUTBOX_DATAGRAMS, "within the outbox");
        assert!(!heard.joined || self.slot != lobby::NO_SLOT, "admitted into a slot");
        Ok(heard)
    }

    /// The pre-game inputs for everyone or for this client, run as they arrive.
    fn run_inputs(
        &mut self,
        mut messages: &[u8],
        count: u8,
        heard: &mut Heard,
        out: &mut Outbox,
    ) -> Result<(), Error> {
        for _ in 0..count {
            let (message, rest) = original_game::next(messages).map_err(Error::Inputs)?;
            messages = rest;
            if message[2] != EVERYONE && message[2] != self.slot {
                continue;
            }
            match message[1] {
                original_game::ENGINE_START_GAME => heard.start = true,
                original_game::ENGINE_CONNECTION_RESPONSE => {}
                _ => match lobby::decode(message) {
                    Ok((_, Lobby::StartLoading { players, seed })) => {
                        heard.load = Some((players, seed));
                    }
                    // Another mode only lets the drawing go on (`EEMLoadMainScreen::Execute` 004b8250).
                    Ok((_, Lobby::LoadMainScreen { mode: 0 })) => {
                        let screen =
                            Lobby::LoadMainScreenResponse { slot: self.slot, index: self.block };
                        self.send_lobby(&screen, out);
                        heard.main_screen = true;
                    }
                    // A type the lobby does not know is another part's: NeoEE's 0x71, which a
                    // NeoEE host relays before the start (`notes/neoee_join.md` 9).
                    Ok(_) | Err(engine::Error::Kind) => {}
                    Err(error) => return Err(Error::Message(error)),
                },
            }
        }
        if !messages.is_empty() {
            return Err(Error::Inputs(original_game::Error::Count));
        }
        assert!(messages.is_empty(), "every input read");
        assert!(heard.load.is_none() || self.slot != lobby::NO_SLOT, "loading when admitted");
        Ok(())
    }

    /// The acknowledgement (0x27), with no inputs of its own, kept for a repeat.
    fn respond(&mut self, number: u32, out: &mut Outbox) {
        let route = Route { for_slot: FROM_HOST, from_slot: self.slot };
        let response = Engine::TickResponse {
            first: self.counted,
            number,
            second: 1,
            count: 0,
            messages: &[],
        };
        let length = engine::encode(route, &response, &mut self.response).expect("15 bytes");
        self.response_length = length;
        out.push(&self.response[..crate::index(length)]);
        assert_eq!(length, 15, "a bare response");
        assert_eq!(self.accepted, number, "acknowledges what it accepted");
    }
}
