//! A host that plays a recorded game back to a fresh original client (`notes/parity.md` 7,
//! `notes/private/parity-runbook.md` 14): the client joins as the recording's client did, and then
//! receives the recording's communications ticks, one at a time, each with the physics ticks,
//! rate, checksum flag and inputs the recorded host sent. Since a lockstep peer's world is its
//! start and those ticks, the client plays the recorded game again, and its checksums can be
//! set beside the recording's; a tick can ask for its out-of-sync dump instead, which is the
//! original's whole state at a tick no recording shows.
//!
//! The protocol is the puppet host's (`original_host`): the connection request is answered by
//! a datagram (0x23, result 1), a tick goes only once the last is acknowledged (0x27) and, when
//! it asked, checksummed (0x32), and an unacknowledged tick is sent again. What differs is where
//! the ticks come from: the caller hands over each recorded tick ([`Replayer::send`]) and decides
//! when, by what the client said ([`Replayer::loaded`], [`Replayer::on_main_screen`]). Whatever
//! the client sends of its own (its inputs on 0x27, statistics, load percentages) is dropped,
//! since the recorded ticks already hold what the recorded client sent.
//!
//! Pure: time passes as an argument, datagrams come in opened and go out unsealed through an
//! [`Outbox`]; the sockets and the cipher are the caller's.

use crate::original_engine::{self as engine, Engine, FROM_HOST, Route};
use crate::original_host::{DATAGRAM_BYTES_MAX, Event, Outbox, TICK_BYTES_MAX};
use crate::original_lobby::{self as lobby, Lobby};
use crate::original_save::{self as save, REQUEST_BYTES_MAX, Request, WAIT_MILLISECONDS};

/// The longest version string kept from the client's request, echoed in the answer.
const VERSION_BYTES_MAX: u32 = engine::TEXT_BYTES_MAX;

/// One recorded communications tick, as the caller hands it over.
#[derive(Clone, Copy, Debug)]
pub struct Recorded<'a> {
    pub ticks: u8,
    pub rate: u8,
    pub checksum: bool,
    pub dump: bool,
    /// The number of inputs and their bytes, each whole with its header.
    pub count: u8,
    pub messages: &'a [u8],
    /// Physics ticks run before it, when it is a game tick: the tick a checksum is of.
    pub physics: Option<u32>,
}

/// How the replay is paced, in milliseconds: before sending an unacknowledged tick again, and
/// how long to wait for a checksum asked for after its tick's acknowledgement.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    pub resend_ms: u32,
    pub checksum_wait_ms: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A datagram that is not a message the client sends.
    Message(engine::Error),
    /// A second client asked to join.
    Late,
}

/// The tick last sent, kept until acknowledged.
#[derive(Clone, Copy, Debug)]
struct Sent {
    bytes: [u8; DATAGRAM_BYTES_MAX as usize],
    length: u32,
    number: u32,
    acknowledged: bool,
    physics: Option<u32>,
    /// A checksum asked and not yet answered.
    checksum: bool,
    dump: bool,
    waited_ms: u32,
}

/// The save request (0x64) last sent, kept until the client says it has saved (0x9a).
#[derive(Clone, Copy, Debug)]
struct Saving {
    bytes: [u8; REQUEST_BYTES_MAX as usize],
    length: u32,
    wait_id: u32,
    waited_ms: u32,
}

/// The replaying host.
#[derive(Clone, Debug)]
pub struct Replayer {
    pace: Pace,
    /// The number of the next tick sent; the 0x23 gives the client the first.
    next_number: u32,
    joined: bool,
    loaded: bool,
    main_screen: bool,
    version: [u8; VERSION_BYTES_MAX as usize],
    version_length: u32,
    /// The client's slot and lobby block, as the recording's 0x23 gave them.
    slot: u8,
    block: u8,
    sent: Option<Sent>,
    saving: Option<Saving>,
    since_sent_ms: u32,
}

impl Replayer {
    /// A host whose first tick is numbered `first_number`, giving the client `slot` and lobby
    /// `block` as the recorded host did.
    pub fn new(first_number: u32, (slot, block): (u8, u8), pace: Pace) -> Replayer {
        assert!(first_number < u32::MAX, "a NeoEE host numbers its first from 0");
        assert!(pace.resend_ms > 0, "a resend after some time");
        let replayer = Replayer {
            pace,
            next_number: first_number,
            joined: false,
            loaded: false,
            main_screen: false,
            version: [0; VERSION_BYTES_MAX as usize],
            version_length: 0,
            slot,
            block,
            sent: None,
            saving: None,
            since_sent_ms: 0,
        };
        assert!(!replayer.joined, "waiting for a client");
        assert!(replayer.sent.is_none(), "nothing sent");
        replayer
    }

    /// Whether a client was admitted.
    pub fn joined(&self) -> bool {
        assert!(self.joined || self.sent.is_none(), "no tick before a join");
        assert!(self.joined || !self.loaded, "no load before a join");
        self.joined
    }

    /// Whether the client said it loaded the game (0x5e).
    pub fn loaded(&self) -> bool {
        assert!(!self.loaded || self.joined, "loaded only once joined");
        assert!(!self.main_screen || self.loaded, "the main screen follows the load");
        self.loaded
    }

    /// Whether the client said it reached the game screen (0x98).
    pub fn on_main_screen(&self) -> bool {
        assert!(!self.main_screen || self.loaded, "the main screen follows the load");
        assert!(!self.main_screen || self.joined, "only once joined");
        self.main_screen
    }

    /// Whether the last tick sent was acknowledged and, if it asked, checksummed, and no save is
    /// waited for: the next may go.
    pub fn answered(&self) -> bool {
        let ticked = self.sent.is_none_or(|s| s.acknowledged && !s.checksum);
        let answered = ticked && self.saving.is_none();
        assert!(self.joined || self.sent.is_none(), "no tick before a join");
        answered
    }

    /// The client's version string, from its request, which the join's answers echo.
    pub fn version(&self) -> &[u8] {
        assert!(self.version_length <= VERSION_BYTES_MAX, "a short version");
        assert!(self.joined || self.version_length == 0, "known once joined");
        &self.version[..crate::index(self.version_length)]
    }

    /// Milliseconds since the last tick went.
    pub fn since_sent_ms(&self) -> u32 {
        assert!(self.joined || self.sent.is_none(), "no tick before a join");
        self.since_sent_ms
    }

    /// The number the next tick is sent under.
    pub fn next_number(&self) -> u32 {
        assert!(!self.joined || self.sent.is_none() || self.next_number > 0, "sent and counted");
        assert!(self.next_number < u32::MAX, "a counter that never wraps in a game");
        self.next_number
    }

    /// Takes an opened datagram from the client.
    pub fn receive(&mut self, datagram: &[u8], out: &mut Outbox) -> Result<Event, Error> {
        let kind = *datagram.get(1).ok_or(Error::Message(engine::Error::Truncated))?;
        if let Some(wait_id) = save::read_answer(datagram) {
            self.saving = self.saving.filter(|s| s.wait_id != wait_id);
            return Ok(Event::Nothing);
        }
        let event = if kind < 0x41 {
            let (_, message) = engine::decode(datagram).map_err(Error::Message)?;
            match message {
                Engine::ConnectionRequest { version, .. } => self.admit(version, out)?,
                Engine::TickResponse { number, .. } => self.acknowledge(number),
                Engine::WorldChecksumResponse { first, second } => self.checksum(first, second),
                Engine::Disconnection { .. } => Event::Left,
                _ => Event::Nothing,
            }
        } else {
            match lobby::decode(datagram) {
                Ok((_, Lobby::StartLoadingResponse { .. })) if self.joined => {
                    let first = !self.loaded;
                    self.loaded = true;
                    if first { Event::Loaded } else { Event::Nothing }
                }
                Ok((_, Lobby::LoadMainScreenResponse { .. })) if self.loaded => {
                    self.main_screen = true;
                    Event::Nothing
                }
                // Everything else the client sends is its own: dropped.
                Ok(_) | Err(engine::Error::Kind) => Event::Nothing,
                Err(error) => return Err(Error::Message(error)),
            }
        };
        assert!(out.count <= 1, "at most the join's answer");
        assert!(event != Event::Joined || self.joined, "a join admits");
        Ok(event)
    }

    /// Lets `elapsed_ms` pass: the unacknowledged tick again, or a checksum that never came.
    pub fn elapse(&mut self, elapsed_ms: u32, out: &mut Outbox) -> Event {
        self.since_sent_ms = self.since_sent_ms.saturating_add(elapsed_ms);
        if let Some(saving) = self.saving.as_mut() {
            saving.waited_ms = saving.waited_ms.saturating_add(elapsed_ms);
            if saving.waited_ms >= WAIT_MILLISECONDS {
                saving.waited_ms = 0;
                out.push(&saving.bytes[..crate::index(saving.length)]);
            }
            return Event::Nothing;
        }
        let Some(sent) = self.sent.as_mut() else { return Event::Nothing };
        sent.waited_ms = sent.waited_ms.saturating_add(elapsed_ms);
        let mut event = Event::Nothing;
        if !sent.acknowledged && sent.waited_ms >= self.pace.resend_ms {
            sent.waited_ms = 0;
            out.push(&sent.bytes[..crate::index(sent.length)]);
        } else if sent.acknowledged && sent.checksum && sent.waited_ms >= self.pace.checksum_wait_ms
        {
            sent.checksum = false;
            event = Event::Missing { tick: sent.physics.unwrap_or(0) };
        }
        assert!(out.count <= 1, "one tick again at most");
        assert!(self.sent.is_some(), "a tick was sent");
        event
    }

    /// Sends `tick` under the next number and keeps it until it is answered.
    pub fn send(&mut self, tick: &Recorded<'_>, out: &mut Outbox) {
        assert!(self.joined, "a tick goes to a client");
        assert!(self.answered(), "one tick outstanding at a time");
        let message = Engine::Tick {
            number: self.next_number,
            ticks: tick.ticks,
            unread: tick.rate,
            checksum: tick.checksum,
            dump: tick.dump,
            count: tick.count,
            messages: tick.messages,
        };
        let route = Route { for_slot: engine::EVERYONE, from_slot: FROM_HOST };
        let mut bytes = [0u8; DATAGRAM_BYTES_MAX as usize];
        let length = engine::encode(route, &message, &mut bytes).expect("a recorded tick fits");
        out.push(&bytes[..crate::index(length)]);
        self.sent = Some(Sent {
            bytes,
            length,
            number: self.next_number,
            acknowledged: false,
            physics: tick.physics,
            // A tick that asks for the dump sends no checksum (005470b0).
            checksum: tick.checksum && !tick.dump,
            dump: tick.dump,
            waited_ms: 0,
        });
        self.next_number += 1;
        self.since_sent_ms = 0;
        assert!(length <= DATAGRAM_BYTES_MAX, "within a datagram");
        assert!(tick.messages.len() <= crate::index(TICK_BYTES_MAX), "a tick the original built");
    }

    /// Asks the client to save under `name`, as the recorded host did before the tick that goes
    /// next: a save changes the game it is made in, so the client must make it too. Quiet, and
    /// not an automatic save, which would trim the client's own; no tick goes until it answers.
    pub fn save(&mut self, name: &[u8], out: &mut Outbox) -> Result<(), save::Error> {
        assert!(self.joined, "a client to ask");
        assert!(self.answered(), "nothing else outstanding");
        let request = Request {
            from_slot: FROM_HOST,
            load: false,
            quiet: 1,
            clock: 0,
            wait_id: self.next_number,
            autosave: false,
            word_10: self.next_number,
            name,
        };
        let mut bytes = [0u8; REQUEST_BYTES_MAX as usize];
        let length = save::write(&request, &mut bytes)?;
        out.push(&bytes[..crate::index(length)]);
        self.saving = Some(Saving { bytes, length, wait_id: request.wait_id, waited_ms: 0 });
        assert!(!self.answered(), "waited for");
        Ok(())
    }

    /// The join's answer (0x23, result 1), the client's own version echoed, as the recorded
    /// host's was; a retry crossing it is answered again, a second client refused.
    fn admit(&mut self, version: &[u8], out: &mut Outbox) -> Result<Event, Error> {
        if self.joined && self.sent.is_some() {
            return Err(Error::Late);
        }
        let first = !self.joined;
        let version = &version[..version.len().min(crate::index(VERSION_BYTES_MAX))];
        self.version[..version.len()].copy_from_slice(version);
        self.version_length = u32::try_from(version.len()).expect("short");
        let response = Engine::ConnectionResponse {
            result: crate::original_join::ACCEPTED,
            unread: self.block,
            slot: self.slot,
            tick: self.next_number,
            version: &self.version[..crate::index(self.version_length)],
        };
        let route = Route { for_slot: engine::EVERYONE, from_slot: FROM_HOST };
        let length = engine::encode(route, &response, out.next()).expect("a short response");
        out.commit(length);
        self.joined = true;
        assert!(length > engine::HEADER_BYTES, "a body");
        assert_eq!(out.count, 1, "the answer went at once");
        Ok(if first { Event::Joined } else { Event::Nothing })
    }

    /// The client acknowledged tick `number`.
    fn acknowledge(&mut self, number: u32) -> Event {
        let Some(sent) = self.sent.as_mut() else { return Event::Nothing };
        if sent.number != number || sent.acknowledged {
            return Event::Nothing;
        }
        sent.acknowledged = true;
        sent.waited_ms = 0;
        let event = match (sent.physics, sent.dump) {
            (Some(tick), true) => Event::Dumped { tick },
            _ => Event::Nothing,
        };
        assert!(self.sent.is_some_and(|s| s.acknowledged), "acknowledged");
        assert!(matches!(event, Event::Nothing | Event::Dumped { .. }), "an ack or a dump");
        event
    }

    /// The client's checksum for tick `number`.
    fn checksum(&mut self, number: u32, value: u32) -> Event {
        let Some(sent) = self.sent.as_mut() else { return Event::Nothing };
        if sent.number != number || !sent.checksum {
            return Event::Nothing;
        }
        let Some(tick) = sent.physics else { return Event::Nothing };
        sent.checksum = false;
        // A checksum can overtake its tick's acknowledgement; it acknowledges it too.
        sent.acknowledged = true;
        assert!(!sent.checksum, "answered once");
        assert!(sent.acknowledged, "acknowledged by its answer");
        Event::Checksum { tick, number, value }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::original_client::Synthetic;
    use std::vec::Vec;

    const PACE: Pace = Pace { resend_ms: 500, checksum_wait_ms: 3000 };

    fn first(out: &Outbox) -> &[u8] {
        out.iter().next().expect("a datagram")
    }

    /// A synthetic client joins and is given the recorded slot and the first number; a tick
    /// handed over reaches it whole, is sent again until acknowledged, and its checksum comes
    /// back as the tick's, after which the next may go.
    #[test]
    fn a_recorded_tick_is_sent_until_answered() {
        let mut host = Replayer::new(5, (1, 1), PACE);
        let mut client = Synthetic::new(b"Probe", b"v2.00.3750", 7);
        let mut out = Outbox::default();
        client.connect(&mut out);
        let mut answer = Outbox::default();
        assert_eq!(host.receive(first(&out), &mut answer), Ok(Event::Joined));
        let mut reply = Outbox::default();
        let heard = client.receive(first(&answer), &mut reply).unwrap();
        assert!(heard.joined, "admitted");
        assert!(host.joined() && host.answered(), "nothing outstanding yet");
        // A pre-game tick first, so the client's counter reaches the game tick's.
        let pre = Recorded {
            ticks: 0xff,
            rate: 20,
            checksum: false,
            dump: false,
            count: 0,
            messages: &[],
            physics: None,
        };
        let mut sent = Outbox::default();
        host.send(&pre, &mut sent);
        assert_eq!(host.next_number(), 6, "numbered on from the first");
        assert!(!host.answered(), "outstanding");
        let mut again = Outbox::default();
        assert_eq!(host.elapse(499, &mut again), Event::Nothing);
        assert_eq!(again.count, 0, "not yet");
        assert_eq!(host.elapse(1, &mut again), Event::Nothing);
        assert_eq!(again.count, 1, "sent again after the resend wait");
        let mut ack = Outbox::default();
        client.receive(first(&sent), &mut ack).unwrap();
        host.receive(first(&ack), &mut Outbox::default()).unwrap();
        assert!(host.answered(), "acknowledged");
        let game = Recorded { ticks: 7, checksum: true, physics: Some(0), ..pre };
        let mut sent = Outbox::default();
        host.send(&game, &mut sent);
        let mut reply = Outbox::default();
        let tick = client.receive(first(&sent), &mut reply).unwrap().tick.expect("a game tick");
        assert_eq!((tick.ticks, tick.rate, tick.checksum), (7, 20, true));
        client.checksummed(tick.number, 0x1234, &mut reply);
        let mut events = Vec::new();
        for datagram in reply.iter() {
            events.push(host.receive(datagram, &mut Outbox::default()).unwrap());
        }
        assert!(events.contains(&Event::Checksum { tick: 0, number: 6, value: 0x1234 }));
        assert!(host.answered(), "acknowledged and checksummed");
    }

    /// A save asked for goes out numbered for the tick it comes before, again until answered, and
    /// holds the next tick back until the client has saved.
    #[test]
    fn a_save_holds_the_next_tick() {
        let mut host = Replayer::new(5, (1, 1), PACE);
        let mut client = Synthetic::new(b"Probe", b"v2.00.3750", 7);
        let (mut out, mut answer) = (Outbox::default(), Outbox::default());
        client.connect(&mut out);
        host.receive(first(&out), &mut answer).unwrap();
        client.receive(first(&answer), &mut Outbox::default()).unwrap();
        let mut asked = Outbox::default();
        host.save(b"Replayed.ees", &mut asked).unwrap();
        let request = save::read(first(&asked)).unwrap();
        assert_eq!((request.word_10, request.name), (5, &b"Replayed.ees"[..]));
        assert!(!request.load && !request.autosave, "one file, and none trimmed");
        assert!(!host.answered(), "waited for");
        let mut again = Outbox::default();
        host.elapse(WAIT_MILLISECONDS - 1, &mut again);
        assert_eq!(again.count, 0, "not yet");
        host.elapse(1, &mut again);
        assert_eq!(first(&again), first(&asked), "asked again");
        let mut wrong = [0u8; 9];
        save::answer(4, 1, &mut wrong).unwrap();
        host.receive(&wrong, &mut Outbox::default()).unwrap();
        assert!(!host.answered(), "another save's answer");
        let mut reply = Outbox::default();
        assert!(client.receive(first(&asked), &mut reply).unwrap().save, "the client saves");
        host.receive(first(&reply), &mut Outbox::default()).unwrap();
        assert!(host.answered(), "saved");
        assert_eq!(host.next_number(), 5, "a save is no tick");
    }

    /// A game NeoEE hosted numbers its ticks from 0 (2026-12-22, `notes/neoee_join.md` 8):
    /// its
    /// recording plays back from there, the first tick taken and answered as any other.
    #[test]
    fn a_neoee_hosts_first_tick_is_0() {
        let mut host = Replayer::new(0, (0, 1), PACE);
        let mut client = Synthetic::new(b"Probe", b"v2.00.3750", 7);
        let (mut out, mut answer) = (Outbox::default(), Outbox::default());
        client.connect(&mut out);
        assert_eq!(host.receive(first(&out), &mut answer), Ok(Event::Joined));
        assert!(client.receive(first(&answer), &mut Outbox::default()).unwrap().joined);
        assert_eq!(host.next_number(), 0, "from the first");
        let pre = Recorded {
            ticks: 0xff,
            rate: 120,
            checksum: false,
            dump: false,
            count: 0,
            messages: &[],
            physics: None,
        };
        let (mut sent, mut reply) = (Outbox::default(), Outbox::default());
        host.send(&pre, &mut sent);
        client.receive(first(&sent), &mut reply).unwrap();
        host.receive(first(&reply), &mut Outbox::default()).unwrap();
        assert!(host.answered(), "acknowledged");
        assert_eq!(host.next_number(), 1, "and counted");
    }

    /// A tick that asks for the dump waits for no checksum, and its acknowledgement says the
    /// dump was written; one whose checksum never comes is reported missing.
    #[test]
    fn a_dump_waits_for_no_checksum() {
        let mut host = Replayer::new(1, (1, 1), PACE);
        let client = Synthetic::new(b"Probe", b"v2.00.3750", 7);
        let mut out = Outbox::default();
        client.connect(&mut out);
        host.receive(first(&out), &mut Outbox::default()).unwrap();
        let dump = Recorded {
            ticks: 7,
            rate: 20,
            checksum: true,
            dump: true,
            count: 0,
            messages: &[],
            physics: Some(14),
        };
        host.send(&dump, &mut Outbox::default());
        let ack = Engine::TickResponse { first: 0, number: 1, second: 0, count: 0, messages: &[] };
        let mut bytes = [0u8; 64];
        let route = Route { for_slot: FROM_HOST, from_slot: 1 };
        let length = engine::encode(route, &ack, &mut bytes).unwrap();
        let event = host.receive(&bytes[..crate::index(length)], &mut Outbox::default());
        assert_eq!(event, Ok(Event::Dumped { tick: 14 }));
        assert!(host.answered(), "no checksum to wait for");
        let asked = Recorded { dump: false, physics: Some(21), ..dump };
        host.send(&asked, &mut Outbox::default());
        let ack = Engine::TickResponse { first: 0, number: 2, second: 0, count: 0, messages: &[] };
        let length = engine::encode(route, &ack, &mut bytes).unwrap();
        host.receive(&bytes[..crate::index(length)], &mut Outbox::default()).unwrap();
        assert!(!host.answered(), "the checksum is awaited");
        assert_eq!(host.elapse(3000, &mut Outbox::default()), Event::Missing { tick: 21 });
        assert!(host.answered(), "given up");
    }
}
