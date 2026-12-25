//! A game over connections: the host's and a client's side of the session, each a state
//! machine over [`Host`] or [`Client`] with the original's timing (`pace`) and connection
//! keeping (`link`). The caller owns the sockets: it passes in each message that arrived with
//! the time, and sends what the session gives it ([`Outbox`]).
//!
//! The host's side welcomes clients into slots (`hello`, `welcome`, with a token to rejoin
//! by), starts the game once every open slot is taken, sends turns when [`Pacer`] says, resends
//! the last turn to whoever has not answered, sends heartbeats in periods without a turn, and
//! removes players who are booted for lagging, voted out of sync ([`Host`]), gone longer than
//! the reconnect window, or who leave. Only the last turn can be unanswered, since no turn
//! goes out until everyone answered the one before: a rejoining client gets it again.
//!
//! The client's side applies turns and answers each with its checksum, answers a resent turn
//! it already applied with the same checksum, counts the host's silence, and paces its
//! connection attempts.
//!
//! Both sides carry chat lines, which never touch the simulation: the host relays a client's
//! line to everyone else ([`HostSession::chat`]). Every removal is announced to the players
//! still connected, the removed one included, with its reason ([`wire::Removal`]), as the
//! original shows a message for each.
//!
//! A game set up in a lobby (`crate::lobby`) starts with its seats already given: the host
//! [`HostSession::expect`]s each with the token the lobby gave it, and each client
//! [`ClientSession::rejoin`]s with its welcome, so the start is a reconnection. Turns go out once
//! every expected player is back, or the start deadline removes the ones that are not.

use crate::link::{Absences, Attempt, Quiet, Retry, Silence};
use crate::pace::{Pacer, Step, Timing};
use crate::wire::Removal;
use crate::{Client, ClientError, Host, HostError, Players, Submitted, wire};
use game::world::PLAYER_COUNT_MAX;

/// Where the session's messages go: the caller sends `message` to `player`'s connection (or,
/// for the host's own slot, applies it locally).
pub trait Outbox {
    fn send(&mut self, player: u8, message: &[u8]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionError {
    Wire(wire::Error),
    Host(HostError),
    Client(ClientError),
    /// A hello the host cannot accept: no free slot, a started game, or a wrong token.
    Refused,
    /// A message that does not belong here (a turn before the welcome, say).
    Unexpected,
}

/// What the host's side did when polled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Polled {
    Idle,
    Sent {
        turn: u32,
    },
    Alive,
    Resent {
        players: u32,
    },
    /// Players removed (booted, voted out, or away too long), one bit each.
    Removed {
        players: u32,
    },
}

/// What a client's message was to the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    Submitted,
    Checksum {
        turn: u32,
    },
    Left,
    /// A chat line: the caller shows it and relays it ([`HostSession::chat`]).
    Chat,
    /// A chat audience: the caller applies it and relays it ([`HostSession::relay`]).
    ChatType,
    /// A migrated game's next turn, which the lost host sent and the returning player applied
    /// but the new host never got: the caller adopts it ([`HostSession::adopt`]).
    Missed {
        turn: u32,
    },
    /// From a player no longer in the game, or a stale answer: dropped.
    Ignored,
}

/// The host's side.
#[derive(Debug)]
pub struct HostSession<'a> {
    host: Host<'a>,
    pacer: Pacer,
    absences: Absences,
    /// Each joined slot's token, to rejoin by; 0 for a slot not joined.
    tokens: [u32; PLAYER_COUNT_MAX],
    joined: u32,
    /// The slots clients may join.
    open: u32,
    /// Players voted out already reported by [`HostSession::poll`].
    voted: u32,
    last: [u8; wire::TURN_BYTES_MAX as usize],
    last_length: u32,
    /// When expected players who have not come back are given up, before the first turn.
    start_deadline_ms: Option<u64>,
    /// The lagging slots last reported (`EEServer+0x332`), and whether anyone lagged at the
    /// last period (the engine's `+0x204`), for [`HostSession::report_lag`].
    lag_reported: u16,
    lagged: bool,
    /// A migrated game waiting for its players to reconnect: no turn goes out until
    /// [`HostSession::release`]; `gone` (one bit each) resign at the release.
    held: bool,
    gone: u32,
}

impl<'a> HostSession<'a> {
    /// A session over `host`: `own` is the host's own slot, `open` the slots clients may join
    /// (one bit each); every other slot is empty.
    pub fn new(mut host: Host<'a>, (own, open): (u8, u32), timing: Timing, now_ms: u64) -> Self {
        assert!(own < host.players(), "the host's own slot is in the game");
        assert_eq!(open & (1 << own), 0, "nobody joins the host's own slot");
        assert_eq!(open >> host.players(), 0, "open slots are in the game");
        assert_eq!(host.turn(), 0, "before the game");
        for player in (0..host.players()).filter(|p| *p != own && open & (1 << p) == 0) {
            host.vacate(player).expect("a fresh host has every slot");
        }
        let mut tokens = [0u32; PLAYER_COUNT_MAX];
        tokens[usize::from(own)] = u32::MAX;
        let session = HostSession {
            host,
            pacer: Pacer::new(timing, now_ms),
            absences: Absences::none(),
            tokens,
            joined: 1 << own,
            open,
            voted: 0,
            last: [0u8; wire::TURN_BYTES_MAX as usize],
            last_length: 0,
            start_deadline_ms: None,
            lag_reported: 0,
            lagged: false,
            held: false,
            gone: 0,
        };
        assert_eq!(session.host.present(), open | (1 << own), "every other slot is empty");
        assert!(!session.ready() || open == 0, "the game waits for its clients");
        session
    }

    /// The session of a peer that takes over a game whose host was lost
    /// (`original_migration`, the elected peer's `EEServer` "Migrated Server"): `host` resumed
    /// at the turn this peer's own client stands at ([`Host::resume`]), `own` its slot,
    /// `expected` the players it waits for with the tokens they rejoin by, `gone` the players
    /// who resign when the game resumes (the old host), and `last` the last turn this peer
    /// applied, which a returning player is sent again as after any reconnection. Turns wait
    /// for [`HostSession::release`].
    pub fn migrated(
        host: Host<'a>,
        (own, expected, gone): (u8, &[(u8, u32)], u32),
        timing: Timing,
        now_ms: u64,
        last: &[u8],
    ) -> Self {
        let open = expected.iter().fold(0u32, |mask, (p, _)| mask | (1 << p));
        assert_eq!(open & (1 << own), 0, "nobody rejoins the new host's own slot");
        assert_eq!(gone & (open | (1 << own)), 0, "the gone are neither expected nor the host");
        assert_eq!(host.present(), open | gone | (1 << own), "the players resumed");
        assert!(last.len() <= wire::TURN_BYTES_MAX as usize, "a turn's length");
        let mut tokens = [0u32; PLAYER_COUNT_MAX];
        tokens[usize::from(own)] = u32::MAX;
        for (player, token) in expected {
            assert!(*token != 0 && *token != u32::MAX, "a client's token");
            tokens[usize::from(*player)] = *token;
        }
        let mut kept = [0u8; wire::TURN_BYTES_MAX as usize];
        kept[..last.len()].copy_from_slice(last);
        let session = HostSession {
            host,
            pacer: Pacer::new(timing, now_ms),
            absences: Absences::none(),
            tokens,
            joined: 1 << own,
            open,
            voted: 0,
            last: kept,
            last_length: u32::try_from(last.len()).expect("a turn's length"),
            start_deadline_ms: None,
            lag_reported: 0,
            lagged: false,
            held: true,
            gone,
        };
        assert_eq!(session.expected(), open, "every expected player awaited");
        assert!(session.held, "turns wait for the release");
        session
    }

    /// Whether a migrated game still waits for its players ([`HostSession::migrated`]).
    pub fn held(&self) -> bool {
        assert!(!self.held || self.gone & self.joined == 0, "the gone never join");
        assert!(self.held || self.gone == 0, "the gone resigned at the release");
        self.held
    }

    /// A migrated game resumes (`EEServer::RestartGame` 004c45bd): the players not back and
    /// the gone are removed, every connected player told they were lost (the original's
    /// migration slot info with no slot marks them out on every peer), and turns go out again.
    /// Returns the players removed.
    pub fn release(&mut self, out: &mut dyn Outbox) -> u32 {
        assert!(self.held, "a held game");
        let missing = self.expected() | self.gone;
        self.held = false;
        self.gone = 0;
        self.notify(missing & self.host.present(), Removal::Lost, out);
        self.remove(missing);
        self.open &= !missing;
        assert!(self.ready(), "everyone left is back");
        assert_eq!(self.host.present() & missing, 0, "the missing resign");
        missing
    }

    /// A client's first message on a new connection. Welcomes it into a slot (the one it
    /// wants if free) with the caller's fresh nonzero `token`, or back into its own slot when
    /// it rejoins with the token it was given; a rejoining client is sent the last turn again.
    /// Returns the slot the connection now speaks for.
    pub fn hello(
        &mut self,
        bytes: &[u8],
        token: u32,
        out: &mut dyn Outbox,
    ) -> Result<u8, SessionError> {
        assert_ne!(token, 0, "a token is never zero");
        let hello = wire::decode_hello(bytes).map_err(SessionError::Wire)?;
        let player = match hello.rejoin {
            None => self.join(hello.wanted, token)?,
            Some((player, given)) => {
                let known = self.tokens[usize::from(player)];
                let present = self.host.present() & (1 << player) != 0;
                if known == 0 || known == u32::MAX || known != given || !present {
                    return Err(SessionError::Refused);
                }
                // An expected player's first connection joins it; a dropped one's returns.
                self.joined |= 1 << player;
                self.absences.returned(player);
                player
            }
        };
        let welcome = wire::Welcome {
            player,
            players: self.host.players(),
            token: self.tokens[usize::from(player)],
        };
        let mut message = [0u8; 16];
        let length = wire::encode_welcome(&welcome, &mut message).expect("sized for it");
        assert_ne!(welcome.token, 0, "a joined slot has a token");
        assert_ne!(welcome.token, u32::MAX, "never the host's own slot");
        out.send(player, &message[..length as usize]);
        if hello.rejoin.is_some() && self.last_length > 0 {
            out.send(player, &self.last[..self.last_length as usize]);
        }
        assert_ne!(self.joined & (1 << player), 0, "the slot is joined");
        assert_eq!(self.absences.absent() & (1 << player), 0, "it is here");
        Ok(player)
    }

    /// The original's join result for a hello [`HostSession::hello`] refused, which the caller
    /// sends back ([`wire::encode_refused`]) before closing the connection: a newcomer's once
    /// the game has started is the game in progress (the original's host refuses a 0x22 then
    /// with 0x2751, `EEHost::HandleClientConnectionRequest` 004c26ff, as it lets nobody join a
    /// game under way); anything else, a full game or a rejoin it does not know, no room.
    pub fn refusal(&self, bytes: &[u8]) -> i32 {
        let newcomer = wire::decode_hello(bytes).is_ok_and(|h| h.rejoin.is_none());
        let result = if newcomer && self.host.turn() > 0 {
            crate::original_join::ALREADY_STARTED
        } else {
            crate::original_join::NO_ROOM
        };
        assert_ne!(result, crate::original_join::ACCEPTED, "a refusal");
        assert!(newcomer || result == crate::original_join::NO_ROOM, "a rejoin finds no room");
        result
    }

    /// A free open slot for a new client, before the game starts.
    fn join(&mut self, wanted: u8, token: u32) -> Result<u8, SessionError> {
        let free = self.open & !self.joined & !self.expected();
        if self.host.turn() > 0 || free == 0 {
            return Err(SessionError::Refused);
        }
        let player = if wanted != wire::ANY_SLOT && free & (1 << wanted) != 0 {
            wanted
        } else {
            u8::try_from(free.trailing_zeros()).expect("a slot")
        };
        self.tokens[usize::from(player)] = token;
        self.joined |= 1 << player;
        assert!(wanted == wire::ANY_SLOT || player == wanted || free & (1 << wanted) == 0);
        assert_ne!(self.open & (1 << player), 0, "an open slot");
        assert_ne!(free & (1 << player), 0, "a free slot");
        assert_eq!(self.tokens[usize::from(player)], token, "its token");
        Ok(player)
    }

    /// Slot `player`, open, is kept for the client the lobby gave `token`: only a hello
    /// rejoining with it takes the slot. Before the game.
    pub fn expect(&mut self, player: u8, token: u32) {
        assert_ne!(self.open & (1 << player), 0, "an open slot");
        assert_eq!(self.joined & (1 << player), 0, "not joined yet");
        assert!(token != 0 && token != u32::MAX, "a client's token");
        assert_eq!(self.host.turn(), 0, "before the game");
        self.tokens[usize::from(player)] = token;
        assert_ne!(self.expected() & (1 << player), 0, "expected");
    }

    /// Open slots kept for a client that has not arrived, one bit each.
    fn expected(&self) -> u32 {
        let kept = (0..self.host.players()).filter(|p| {
            let p = usize::from(*p);
            self.tokens[p] != 0 && self.tokens[p] != u32::MAX && self.joined & (1 << p) == 0
        });
        let mask = kept.fold(0u32, |mask, p| mask | (1 << p));
        assert_eq!(mask & self.joined, 0, "a joined slot is not awaited");
        assert_eq!(mask & !self.open, 0, "only open slots are kept");
        mask
    }

    /// Expected players not back by `deadline_ms` are removed and the game starts without
    /// them, as the original announces a player who never loaded as gone.
    pub fn set_start_deadline(&mut self, deadline_ms: u64) {
        assert_eq!(self.host.turn(), 0, "before the game");
        self.start_deadline_ms = Some(deadline_ms);
        assert_eq!(self.start_deadline_ms, Some(deadline_ms));
    }

    /// Whether every open slot is taken, so that turns go out.
    pub fn ready(&self) -> bool {
        let all = self.open | self.joined;
        assert_eq!(self.joined & !all, 0, "only open slots and the host's are joined");
        assert!(self.joined != 0, "the host's own slot is joined");
        let ready = self.joined == all;
        assert!(ready || self.host.turn() == 0 || self.held, "turns go out once all joined");
        ready
    }

    /// A message from `player`'s connection at `now_ms`.
    pub fn receive(
        &mut self,
        player: u8,
        bytes: &[u8],
        now_ms: u64,
    ) -> Result<Heard, SessionError> {
        assert!(player < self.host.players(), "a connection speaks for a slot");
        let heard = match bytes.first().copied() {
            Some(wire::KIND_SUBMIT) => {
                let (sequence, action) = wire::decode_submit(bytes).map_err(SessionError::Wire)?;
                match self.host.submit(Submitted { player, sequence, action }) {
                    // A full host drops the command, as a full queue would.
                    Ok(()) | Err(HostError::Full) => Heard::Submitted,
                    Err(_) => Heard::Ignored,
                }
            }
            Some(wire::KIND_CHECKSUM) => self.checksum(player, bytes, now_ms)?,
            Some(wire::KIND_CHAT) => {
                wire::decode_chat(bytes).map_err(SessionError::Wire)?;
                if self.host.present() & (1 << player) == 0 { Heard::Ignored } else { Heard::Chat }
            }
            Some(wire::KIND_CHAT_TYPE) => {
                let (from, _, _) = wire::decode_chat_type(bytes).map_err(SessionError::Wire)?;
                let speaking = from == player && self.host.present() & (1 << player) != 0;
                if speaking { Heard::ChatType } else { Heard::Ignored }
            }
            Some(wire::KIND_TURN) => self.missed(player, bytes)?,
            Some(wire::KIND_LEAVE) => {
                wire::decode_bare(wire::KIND_LEAVE, bytes).map_err(SessionError::Wire)?;
                self.absences.returned(player);
                self.pacer.forget(player);
                match self.host.leave(player) {
                    Ok(()) => Heard::Left,
                    Err(_) => Heard::Ignored,
                }
            }
            _ => return Err(SessionError::Wire(wire::Error::Kind)),
        };
        assert!(heard != Heard::Left || self.host.present() & (1 << player) == 0, "gone");
        assert_eq!(self.host.lagging() & !self.host.present(), 0, "only players lag");
        Ok(heard)
    }

    /// A turn a returning player sends back (`Guest`'s catch-up in the app): heard only while a
    /// migrated game waits for its players, from a player in the game, and only when it is the
    /// turn this host would send next, granting from the tick it stands at. Anything else is
    /// stale or not this game's, and dropped.
    fn missed(&self, player: u8, bytes: &[u8]) -> Result<Heard, SessionError> {
        let (turn, _) = wire::decode_turn(bytes).map_err(SessionError::Wire)?;
        let present = self.host.present() & (1 << player) != 0;
        let next = turn.turn == self.host.turn() && turn.first_tick == self.host.tick();
        let heard = if self.held && present && next {
            Heard::Missed { turn: turn.turn }
        } else {
            Heard::Ignored
        };
        assert!(heard == Heard::Ignored || self.held, "only a held game adopts");
        assert!(heard == Heard::Ignored || turn.turn >= self.host.turn(), "never an old turn");
        Ok(heard)
    }

    /// Adopts `bytes`, a turn heard as [`Heard::Missed`] from `from`, as this host's own
    /// ([`Host::adopt`]): it becomes the last turn, which a player rejoining later is sent, and
    /// goes now to every other connected player, the host's own slot among them, so the peers
    /// that never got it apply it before the game resumes. **[port: the original has no
    /// catch-up; a client ahead of the new host runs the new host's communications tick of the
    /// same number again, `notes/network_messages.md` 7.3.1.]**
    pub fn adopt(
        &mut self,
        from: u8,
        bytes: &[u8],
        out: &mut dyn Outbox,
    ) -> Result<u32, SessionError> {
        assert!(self.held, "only a held game adopts");
        assert!(bytes.len() <= self.last.len(), "a turn's length");
        let (turn, _) = wire::decode_turn(bytes).map_err(SessionError::Wire)?;
        self.host.adopt(&turn).map_err(SessionError::Host)?;
        self.last[..bytes.len()].copy_from_slice(bytes);
        self.last_length = u32::try_from(bytes.len()).expect("a turn's length");
        let reach = self.joined & !self.absences.absent() & self.host.present() & !(1 << from);
        self.broadcast(reach, out);
        assert_eq!(self.host.turn(), turn.turn + 1, "the turn after it is next");
        assert_eq!(self.host.lagging(), 0, "the adopted turn is taken as answered");
        Ok(turn.turn)
    }

    fn checksum(&mut self, player: u8, bytes: &[u8], now_ms: u64) -> Result<Heard, SessionError> {
        let (turn, value) = wire::decode_checksum(bytes).map_err(SessionError::Wire)?;
        let heard = match self.host.checksum(player, turn, value) {
            Ok(()) => {
                self.pacer.answered(player, turn, now_ms);
                Heard::Checksum { turn }
            }
            // A player no longer in the game, or an answer to a turn long agreed.
            Err(HostError::NoSuchPlayer) => Heard::Ignored,
            Err(HostError::BadTurn) if turn < self.host.turn() => Heard::Ignored,
            Err(error) => return Err(SessionError::Host(error)),
        };
        let last = turn + 1 == self.host.turn();
        let cleared = self.host.lagging() & (1 << player) == 0;
        assert!(heard == Heard::Ignored || !last || cleared, "an answer clears its lag");
        assert!(heard == Heard::Ignored || turn < self.host.turn(), "only sent turns count");
        Ok(heard)
    }

    /// `player`'s connection dropped at `now_ms`: its slot is kept for the reconnect window.
    pub fn dropped(&mut self, player: u8, now_ms: u64) {
        assert!(player < self.host.players(), "a slot");
        assert_ne!(self.tokens[usize::from(player)], u32::MAX, "the host's own slot is local");
        if self.host.present() & (1 << player) != 0 {
            self.absences.dropped(player, now_ms);
        }
        assert!(self.absences.absent() & !self.host.present() == 0, "only players are away");
    }

    /// The host's timers at `now_ms`: removals first, then the send timer.
    pub fn poll(&mut self, now_ms: u64, out: &mut dyn Outbox) -> Result<Polled, SessionError> {
        let expired = self.absences.expired(now_ms) & self.host.present();
        let voted = self.host.removed() & !self.voted;
        self.voted |= voted;
        if expired | voted != 0 {
            self.notify(voted, Removal::OutOfSync, out);
            self.notify(expired, Removal::Lost, out);
            self.remove(expired);
            self.remove(voted);
            return Ok(Polled::Removed { players: expired | voted });
        }
        if self.held {
            return Ok(Polled::Idle);
        }
        if !self.ready() {
            let missing = self.expected();
            if missing != 0 && self.start_deadline_ms.is_some_and(|d| now_ms >= d) {
                self.remove(missing);
                self.open &= !missing;
                self.notify(missing, Removal::Absent, out);
                return Ok(Polled::Removed { players: missing });
            }
            return Ok(Polled::Idle);
        }
        let reach = self.host.present() & !self.absences.absent();
        assert_eq!(reach & !self.joined, 0, "only joined slots are reached");
        assert_eq!(expired | voted, 0, "removals were handled first");
        let lagging = self.host.lagging() & self.host.present();
        let step = self.pacer.poll(now_ms, self.host.lagging(), self.host.present());
        let (period, resent) = (step != Step::Wait, matches!(step, Step::Resend { .. }));
        let polled = match step {
            Step::Wait => Polled::Idle,
            Step::Send { ticks } => {
                let length = self.host.send(ticks, &mut self.last).map_err(SessionError::Host)?;
                self.last_length = length;
                let turn = self.host.turn() - 1;
                self.pacer.sent(turn, now_ms);
                self.broadcast(reach, out);
                Polled::Sent { turn }
            }
            Step::Alive => {
                let mut alive = [0u8; 1];
                wire::encode_bare(wire::KIND_ALIVE, &mut alive).expect("one byte");
                assert_ne!(self.host.lagging(), 0, "a heartbeat only in a stalled period");
                for player in (0..self.host.players()).filter(|p| reach & (1 << p) != 0) {
                    out.send(player, &alive);
                }
                Polled::Alive
            }
            Step::Resend { players } => {
                self.broadcast(players & reach, out);
                Polled::Resent { players }
            }
            Step::Boot { players } => {
                self.notify(players & self.host.present(), Removal::Lagging, out);
                self.remove(players & self.host.present());
                Polled::Removed { players }
            }
        };
        if period {
            self.report_lag((lagging, resent), out);
        }
        assert!(self.last_length > 0 || self.host.turn() == 0, "a sent turn is kept");
        assert!(!matches!(polled, Polled::Sent { turn } if turn + 1 != self.host.turn()));
        Ok(polled)
    }

    /// One period's lag report, of the slots that had not answered the last turn when the period
    /// began (the engine's `TuneServer` 100556b5 calling
    /// `EEServer::ReportLaggers` 004c470e): while anyone lags, and once more after, the lagging
    /// slots and whether the last turn went out again this period go to every connected player,
    /// unless the slots are those last reported and nothing was resent. The original numbers its
    /// bits by player number (`1 << (+0x45c - 1)`, 004c470e), the port by slot. Its laggers are
    /// the same clients: `TuneServer` and `TuneForSlowNetwork` (100551b1) fill the list from the
    /// awaited tick's (`+0x1a0`) answers (100502e9 over 1004f46a's map), taking each slot whose
    /// answered byte (`+0xd`) is not 1 **[sure]**. **[port: the original collects them only in a
    /// period that raised the send interval or in state 3; the port every period]**.
    fn report_lag(&mut self, (lagging, resent): (u32, bool), out: &mut dyn Outbox) {
        let lagging = u16::try_from(lagging & 0xffff).expect("sixteen slots");
        let report = lagging != 0 || self.lagged;
        self.lagged = lagging != 0;
        if !report || (lagging == self.lag_reported && !resent) {
            return;
        }
        self.lag_reported = lagging;
        let mut message = [0u8; 4];
        wire::encode_lag(lagging, resent, &mut message).expect("four bytes");
        let reached = self.joined & !self.absences.absent() & self.host.present();
        for player in (0..self.host.players()).filter(|p| reached & (1 << p) != 0) {
            out.send(player, &message);
        }
        assert_eq!(self.lag_reported, lagging, "kept as reported");
        assert_eq!(message[0], wire::KIND_LAG, "a lag status");
    }

    /// Tells every connected player, those named included, that `players` (one bit each) are
    /// removed for `reason`. A player the caller removes itself (one who left) is announced
    /// the same way.
    pub fn notify(&mut self, players: u32, reason: Removal, out: &mut dyn Outbox) {
        assert_eq!(players >> self.host.players(), 0, "only players");
        if players == 0 {
            return;
        }
        let reached = self.joined & !self.absences.absent() & (self.host.present() | players);
        let mut message = [0u8; 3];
        for removed in (0..self.host.players()).filter(|p| players & (1 << p) != 0) {
            wire::encode_removed(removed, reason, &mut message).expect("three bytes");
            for player in (0..self.host.players()).filter(|p| reached & (1 << p) != 0) {
                out.send(player, &message);
            }
        }
        assert_eq!(reached & !self.joined, 0, "only joined players hear it");
        assert_eq!(message[0], wire::KIND_REMOVED, "a removal notice");
    }

    /// Sends a chat line from `from` (a client's, heard as [`Heard::Chat`], or the host's own)
    /// to every other connected player still in the game. A line longer than
    /// [`wire::CHAT_BYTES_MAX`] is refused.
    pub fn chat(
        &mut self,
        from: u8,
        text: &[u8],
        out: &mut dyn Outbox,
    ) -> Result<(), SessionError> {
        assert!(from < self.host.players(), "a slot speaks");
        let mut message = [0u8; 3 + wire::CHAT_BYTES_MAX as usize];
        let length = wire::encode_chat(from, text, &mut message).ok_or(SessionError::Unexpected)?;
        let reached = self.joined & !self.absences.absent() & self.host.present() & !(1 << from);
        for player in (0..self.host.players()).filter(|p| reached & (1 << p) != 0) {
            out.send(player, &message[..length as usize]);
        }
        assert_eq!(reached & (1 << from), 0, "never back to the speaker");
        assert!(length >= 3, "a chat's header");
        Ok(())
    }

    /// Sends `message` (a chat audience heard as [`Heard::ChatType`], or the host's own) from
    /// `from` to every other connected player still in the game, as [`HostSession::chat`] sends
    /// a line.
    pub fn relay(&mut self, from: u8, message: &[u8], out: &mut dyn Outbox) {
        assert!(from < self.host.players(), "a slot speaks");
        assert_eq!(message.first(), Some(&wire::KIND_CHAT_TYPE), "only a chat audience");
        let reached = self.joined & !self.absences.absent() & self.host.present() & !(1 << from);
        for player in (0..self.host.players()).filter(|p| reached & (1 << p) != 0) {
            out.send(player, message);
        }
        assert_eq!(reached & (1 << from), 0, "never back to the speaker");
    }

    /// Sends the last turn to `players`.
    fn broadcast(&mut self, players: u32, out: &mut dyn Outbox) {
        assert!(self.last_length > 0, "a turn was sent");
        assert_eq!(self.last[0], wire::KIND_TURN, "the last message is a turn");
        for player in (0..self.host.players()).filter(|p| players & (1 << p) != 0) {
            out.send(player, &self.last[..self.last_length as usize]);
        }
        assert_eq!(players >> self.host.players(), 0, "only players");
    }

    /// Removes `players` (one bit each) still in the game; voted-out players are already out.
    fn remove(&mut self, players: u32) {
        let resigned = self.host.present() & players;
        for player in (0..self.host.players()).filter(|p| players & (1 << p) != 0) {
            let _ = self.host.leave(player);
            self.absences.returned(player);
            self.pacer.forget(player);
        }
        assert_eq!(resigned & !players, 0, "only those named");
        assert_eq!(self.host.present() & players, 0, "removed");
        assert_eq!(self.absences.absent() & players, 0, "no longer awaited");
    }

    /// The last turn sent, as sent.
    pub fn last(&self) -> &[u8] {
        assert!(self.last_length <= wire::TURN_BYTES_MAX, "a turn's length");
        assert!(self.last_length > 0 || self.host.turn() == 0, "a sent turn is kept");
        &self.last[..self.last_length as usize]
    }

    pub fn host(&self) -> &Host<'a> {
        assert!(self.joined != 0, "the host's own slot is joined");
        assert_eq!(self.voted & !self.host.removed(), 0, "reported removals happened");
        &self.host
    }
}

/// What a message from the host was to the client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Got {
    Welcome(wire::Welcome),
    Alive,
    /// A turn applied; the reply (its checksum, `reply` bytes) goes to the host.
    Turn {
        turn: u32,
        reply: u32,
    },
    /// The last turn again: the reply repeats its checksum.
    Again {
        turn: u32,
        reply: u32,
    },
    /// An older turn again: nothing to do.
    Stale,
    /// A chat line from slot `from` ([`wire::decode_chat`] reads it).
    Chat {
        from: u8,
    },
    /// Slot `from`'s chat audience: its chat type and custom recipients
    /// ([`wire::decode_chat_type`]).
    ChatType {
        from: u8,
        kind: u8,
        custom: u32,
    },
    /// The host removed slot `player` for `reason`; when it is this client, the game is over
    /// for it.
    Removed {
        player: u8,
        reason: Removal,
    },
    /// The host's lag status: the lagging slots, a bit each, and whether it resent the last
    /// turn this period; the caller shows a notice when it did (`ShowLagStatus` 0066218b).
    Lag {
        lagging: u16,
        resent: bool,
    },
}

/// A client's side.
#[derive(Clone, Copy, Debug)]
pub struct ClientSession {
    client: Option<Client>,
    welcome: Option<wire::Welcome>,
    wanted: u8,
    silence: Silence,
    retry: Retry,
}

impl ClientSession {
    /// A client that would like slot `wanted` ([`wire::ANY_SLOT`] for any).
    pub fn new(wanted: u8, now_ms: u64) -> ClientSession {
        assert!(wanted == wire::ANY_SLOT || usize::from(wanted) < PLAYER_COUNT_MAX, "a slot");
        let session = ClientSession {
            client: None,
            welcome: None,
            wanted,
            silence: Silence::new(now_ms),
            retry: Retry::fresh(),
        };
        assert!(session.client.is_none(), "not welcomed yet");
        assert_eq!(session.retry.tries(), 0, "no attempt yet");
        session
    }

    /// A client the lobby already welcomed (`crate::lobby`): its hellos rejoin its slot with
    /// the token it was given, so the game's first connection is a reconnection.
    pub fn rejoin(welcome: wire::Welcome, now_ms: u64) -> ClientSession {
        assert!(welcome.player < welcome.players, "a slot of the game");
        assert!(welcome.token != 0 && welcome.token != u32::MAX, "a client's token");
        let session = ClientSession {
            client: Some(Client::new(welcome.player)),
            welcome: Some(welcome),
            wanted: welcome.player,
            silence: Silence::new(now_ms),
            retry: Retry::fresh(),
        };
        assert_eq!(session.turn(), 0, "before the game");
        session
    }

    /// Whether to (re)connect and say hello now.
    pub fn connect(&mut self, now_ms: u64) -> Attempt {
        let before = self.retry.tries();
        let attempt = self.retry.poll(now_ms);
        assert!(attempt != Attempt::Try || self.retry.tries() == before + 1, "one more attempt");
        assert!(attempt == Attempt::Try || self.retry.tries() == before, "no attempt counted");
        assert!(attempt != Attempt::Try || self.retry.tries() > 0, "an attempt counted");
        assert!(attempt != Attempt::GiveUp || self.retry.tries() > 0, "after trying");
        attempt
    }

    /// The hello to send on a new connection: a join, or a rejoin once welcomed.
    pub fn hello(&self, out: &mut [u8]) -> u32 {
        let rejoin = self.welcome.map(|w| (w.player, w.token));
        let hello = wire::Hello { wanted: self.wanted, rejoin };
        let length = wire::encode_hello(&hello, out).expect("a hello fits");
        assert!(length > 1, "a hello has a body");
        assert_eq!(out[2], u8::from(rejoin.is_some()), "a rejoin once welcomed");
        assert_eq!(out[0], wire::KIND_HELLO, "a hello");
        length
    }

    /// A message from the host at `now_ms`. A turn is applied to `world` with `players`
    /// thinking, and its checksum written into `reply` for the caller to send.
    pub fn receive(
        &mut self,
        bytes: &[u8],
        now_ms: u64,
        (world, players): (&mut game::world::World<'_>, &mut dyn Players),
        reply: &mut [u8],
    ) -> Result<Got, SessionError> {
        let got = match bytes.first().copied() {
            Some(wire::KIND_WELCOME) => {
                let welcome = wire::decode_welcome(bytes).map_err(SessionError::Wire)?;
                if self.welcome.is_some_and(|w| w != welcome) {
                    return Err(SessionError::Unexpected);
                }
                self.welcome = Some(welcome);
                self.client.get_or_insert(Client::new(welcome.player));
                self.retry.answered();
                self.silence.heard(now_ms, false);
                Got::Welcome(welcome)
            }
            Some(wire::KIND_ALIVE) => {
                wire::decode_bare(wire::KIND_ALIVE, bytes).map_err(SessionError::Wire)?;
                self.silence.heard(now_ms, false);
                Got::Alive
            }
            Some(wire::KIND_CHAT) => {
                let (from, _) = wire::decode_chat(bytes).map_err(SessionError::Wire)?;
                self.silence.heard(now_ms, false);
                Got::Chat { from }
            }
            Some(wire::KIND_CHAT_TYPE) => {
                let (from, kind, custom) =
                    wire::decode_chat_type(bytes).map_err(SessionError::Wire)?;
                self.silence.heard(now_ms, false);
                Got::ChatType { from, kind, custom }
            }
            Some(wire::KIND_LAG) => {
                let (lagging, resent) = wire::decode_lag(bytes).map_err(SessionError::Wire)?;
                self.silence.heard(now_ms, false);
                Got::Lag { lagging, resent }
            }
            Some(wire::KIND_REMOVED) => {
                let (player, reason) = wire::decode_removed(bytes).map_err(SessionError::Wire)?;
                self.silence.heard(now_ms, false);
                Got::Removed { player, reason }
            }
            Some(wire::KIND_TURN) => {
                let client = self.client.as_mut().ok_or(SessionError::Unexpected)?;
                self.silence.heard(now_ms, true);
                let applied = client.apply(bytes, world, players);
                let next = client.turn();
                let mut answer = |turn| {
                    let value = players.checksum(world);
                    wire::encode_checksum(turn, value, reply).expect("a checksum fits")
                };
                match applied {
                    Ok(turn) => Got::Turn { turn, reply: answer(turn) },
                    Err(ClientError::Stale { turn }) if turn + 1 == next => {
                        Got::Again { turn, reply: answer(turn) }
                    }
                    Err(ClientError::Stale { .. }) => Got::Stale,
                    Err(error) => return Err(SessionError::Client(error)),
                }
            }
            _ => return Err(SessionError::Wire(wire::Error::Kind)),
        };
        assert!(
            self.welcome.is_some() || !matches!(got, Got::Turn { .. } | Got::Again { .. }),
            "turns only after a welcome"
        );
        assert!(!matches!(got, Got::Turn { reply: 0, .. }), "a turn is answered");
        Ok(got)
    }

    /// The host's silence at `now_ms`.
    pub fn poll(&self, now_ms: u64) -> Quiet {
        let quiet = self.silence.poll(now_ms);
        assert!(quiet != Quiet::Lost || self.client.is_some(), "lost only once playing");
        assert!(quiet != Quiet::Lost || self.turn() > 0, "lost only after a turn");
        assert!(self.client.is_some() == self.welcome.is_some(), "a client once welcomed");
        quiet
    }

    /// The connection broke: connect again, from the first attempt.
    pub fn lost(&mut self) {
        let turn = self.turn();
        self.retry.restart();
        assert_eq!(self.retry.tries(), 0, "from the first attempt");
        assert_eq!(self.turn(), turn, "the game is kept to rejoin");
        assert!(self.client.is_none() || self.welcome.is_some(), "keeps its slot to rejoin");
    }

    /// The client applying the turns, once welcomed: a peer elected to host after its host
    /// was lost plays its own slot on with it.
    pub fn client(&self) -> Option<Client> {
        assert!(self.client.is_some() == self.welcome.is_some(), "a client once welcomed");
        assert!(self.client.is_none_or(|c| c.turn() == self.turn()), "the same turn");
        self.client
    }

    pub fn welcome(&self) -> Option<wire::Welcome> {
        assert!(self.client.is_some() == self.welcome.is_some(), "a client once welcomed");
        assert!(self.welcome.is_none_or(|w| w.player < w.players), "a slot of the game");
        self.welcome
    }

    /// The next turn expected (0 before the welcome).
    pub fn turn(&self) -> u32 {
        let turn = self.client.map_or(0, |c| c.turn());
        assert!(self.client.is_some() || turn == 0, "no turn before the welcome");
        assert!(turn < u32::MAX, "turns are counted");
        turn
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game::command::Action;

    struct Sent {
        messages: [(u8, u8, u32); 64],
        count: usize,
    }

    impl Default for Sent {
        fn default() -> Sent {
            Sent { messages: [(0, 0, 0); 64], count: 0 }
        }
    }

    impl Outbox for Sent {
        fn send(&mut self, player: u8, message: &[u8]) {
            let turn = match message[0] {
                wire::KIND_TURN => wire::decode_turn(message).unwrap().0.turn,
                _ => 0,
            };
            self.messages[self.count] = (player, message[0], turn);
            self.count += 1;
        }
    }

    impl Sent {
        fn take(&mut self) -> &[(u8, u8, u32)] {
            let count = core::mem::take(&mut self.count);
            &self.messages[..count]
        }
    }

    fn checksum(
        session: &mut HostSession<'_>,
        player: u8,
        turn: u32,
        value: u64,
        now: u64,
    ) -> Heard {
        let mut bytes = [0u8; 16];
        let length = wire::encode_checksum(turn, value, &mut bytes).unwrap() as usize;
        session.receive(player, &bytes[..length], now).unwrap()
    }

    fn hello(
        session: &mut HostSession<'_>,
        hello: wire::Hello,
        token: u32,
        out: &mut Sent,
    ) -> Result<u8, SessionError> {
        let mut bytes = [0u8; 16];
        let length = wire::encode_hello(&hello, &mut bytes).unwrap() as usize;
        session.hello(&bytes[..length], token, out)
    }

    /// Clients join the free slots (the one wanted if free), the game starts when every open
    /// slot is taken, a late join is refused, and a rejoin needs the slot's token; a rejoining
    /// client is welcomed back and sent the last turn again.
    #[test]
    fn clients_join_and_rejoin() {
        let empty = Submitted { player: 0, sequence: 0, action: Action::Resign };
        let mut pending = [empty; 8];
        let host = Host::new(4, &mut pending);
        let mut session = HostSession::new(host, (0, 0b0110), Timing::ORIGINAL, 0);
        let mut out = Sent::default();
        assert_eq!(session.host().present(), 0b0111, "slot 3 is empty");
        assert!(!session.ready());
        assert_eq!(session.poll(0, &mut out), Ok(Polled::Idle), "waiting for players");
        let any = wire::Hello { wanted: wire::ANY_SLOT, rejoin: None };
        assert_eq!(
            hello(&mut session, wire::Hello { wanted: 2, rejoin: None }, 7, &mut out),
            Ok(2)
        );
        assert_eq!(hello(&mut session, any, 9, &mut out), Ok(1), "the free slot");
        assert_eq!(out.take(), [(2, wire::KIND_WELCOME, 0), (1, wire::KIND_WELCOME, 0)]);
        assert!(session.ready());
        assert_eq!(hello(&mut session, any, 11, &mut out), Err(SessionError::Refused), "full");
        let mut any_bytes = [0u8; 16];
        let any_length = wire::encode_hello(&any, &mut any_bytes).unwrap() as usize;
        let no_room = crate::original_join::NO_ROOM;
        assert_eq!(session.refusal(&any_bytes[..any_length]), no_room, "full before the game");
        assert_eq!(session.poll(0, &mut out), Ok(Polled::Sent { turn: 0 }));
        assert_eq!(out.take(), [(0, 1, 0), (1, 1, 0), (2, 1, 0)], "to every player");
        // A newcomer once the game runs is told it is in progress (the original's 0x2751).
        let started = crate::original_join::ALREADY_STARTED;
        assert_eq!(session.refusal(&any_bytes[..any_length]), started, "in progress");
        session.dropped(2, 100);
        let wrong = wire::Hello { wanted: 2, rejoin: Some((2, 9)) };
        assert_eq!(hello(&mut session, wrong, 13, &mut out), Err(SessionError::Refused), "token");
        let mut wrong_bytes = [0u8; 16];
        let wrong_length = wire::encode_hello(&wrong, &mut wrong_bytes).unwrap() as usize;
        assert_eq!(session.refusal(&wrong_bytes[..wrong_length]), no_room, "a rejoin unknown");
        let right = wire::Hello { wanted: 2, rejoin: Some((2, 7)) };
        assert_eq!(hello(&mut session, right, 13, &mut out), Ok(2));
        assert_eq!(out.take(), [(2, wire::KIND_WELCOME, 0), (2, wire::KIND_TURN, 0)]);
    }

    /// With simulated time: a player whose answers are lost is resent the turn and, answering
    /// the resend, the game goes on; a dropped player not back within 20 s is removed and
    /// resigns in the next turn; a player outvoted on a checksum is removed.
    #[test]
    fn lost_answers_drops_and_votes() {
        let empty = Submitted { player: 0, sequence: 0, action: Action::Resign };
        let mut pending = [empty; 8];
        let mut host = Host::new(4, &mut pending);
        host.set_vote_from(0);
        let mut session = HostSession::new(host, (0, 0b1110), Timing::ORIGINAL, 0);
        let mut out = Sent::default();
        for (slot, token) in [(1, 3), (2, 5), (3, 8)] {
            let wanted = wire::Hello { wanted: slot, rejoin: None };
            assert_eq!(hello(&mut session, wanted, token, &mut out), Ok(slot));
        }
        out.take();
        assert_eq!(session.poll(0, &mut out), Ok(Polled::Sent { turn: 0 }));
        for player in [0, 1, 2] {
            checksum(&mut session, player, 0, 42, 20);
        }
        // Player 3's answer is lost: a heartbeat, then a resend on the second period.
        assert_eq!(session.poll(350, &mut out), Ok(Polled::Alive));
        assert_eq!(session.poll(700, &mut out), Ok(Polled::Resent { players: 0b1000 }));
        out.take();
        assert_eq!(checksum(&mut session, 3, 0, 42, 720), Heard::Checksum { turn: 0 });
        assert_eq!(session.poll(1050, &mut out), Ok(Polled::Sent { turn: 1 }));
        // Player 2 drops and does not come back.
        session.dropped(2, 1100);
        for player in [0, 1, 3] {
            checksum(&mut session, player, 1, 43, 1120);
        }
        let mut now = 1100;
        let removed = loop {
            now += 350;
            out.take();
            match session.poll(now, &mut out).unwrap() {
                Polled::Removed { players } => break players,
                Polled::Alive | Polled::Resent { .. } | Polled::Idle => {}
                polled => panic!("{polled:?}"),
            }
        };
        assert_eq!(removed, 0b0100, "player 2");
        assert!(now >= 21_100, "after the window, or ten resends: {now}");
        assert_eq!(session.poll(now + 1000, &mut out), Ok(Polled::Sent { turn: 2 }));
        let (_, mut commands) = wire::decode_turn(session.last()).unwrap();
        assert_eq!(commands.next().map(|c| (c.player, c.action)), Some((2, Action::Resign)));
        // Player 3 disagrees with the other two and is voted out.
        checksum(&mut session, 0, 2, 44, now + 1010);
        checksum(&mut session, 1, 2, 44, now + 1010);
        checksum(&mut session, 3, 2, 99, now + 1010);
        assert_eq!(session.host().desync(), Some(2));
        assert_eq!(session.poll(now + 1020, &mut out), Ok(Polled::Removed { players: 0b1000 }));
        assert_eq!(session.host().present(), 0b0011);
        assert_eq!(checksum(&mut session, 3, 2, 99, now + 1030), Heard::Ignored, "gone");
    }

    /// The lag status (`EEServer::ReportLaggers`): a period that begins with a slot not
    /// answering tells everyone that slot, a resend tells it again with the flag set, a period
    /// with the same slots and no resend tells nothing, and the first period after everyone
    /// answered tells the empty mask once. The message is four bytes.
    #[test]
    fn lagging_players_are_reported() {
        let empty = Submitted { player: 0, sequence: 0, action: Action::Resign };
        let mut pending = [empty; 8];
        let host = Host::new(3, &mut pending);
        let mut session = HostSession::new(host, (0, 0b110), Timing::ORIGINAL, 0);
        let mut out = Sent::default();
        for (slot, token) in [(1, 3), (2, 5)] {
            let wanted = wire::Hello { wanted: slot, rejoin: None };
            assert_eq!(hello(&mut session, wanted, token, &mut out), Ok(slot));
        }
        out.take();
        assert_eq!(session.poll(0, &mut out), Ok(Polled::Sent { turn: 0 }));
        assert!(out.take().iter().all(|m| m.1 == wire::KIND_TURN), "no lag before a period");
        checksum(&mut session, 0, 0, 42, 20);
        checksum(&mut session, 1, 0, 42, 20);
        // The players told, a bit each.
        let lag = |out: &mut Sent| -> u32 {
            out.take().iter().filter(|m| m.1 == wire::KIND_LAG).fold(0, |a, m| a | 1 << m.0)
        };
        // The next period's step, polling every 10 ms from `now`.
        let mut now = 20u64;
        let mut period = |session: &mut HostSession<'_>, out: &mut Sent| loop {
            now += 10;
            let polled = session.poll(now, out).unwrap();
            if polled != Polled::Idle {
                break (polled, now);
            }
        };
        assert_eq!(period(&mut session, &mut out).0, Polled::Alive);
        assert_eq!(lag(&mut out), 0b111, "slot 2 lags: everyone is told");
        assert_eq!(period(&mut session, &mut out).0, Polled::Resent { players: 0b100 });
        assert_eq!(lag(&mut out), 0b111, "resent: told again with the flag");
        assert_eq!(period(&mut session, &mut out).0, Polled::Alive);
        assert_eq!(lag(&mut out), 0, "the same slot, nothing resent");
        checksum(&mut session, 2, 0, 42, 1100);
        let (sent, at) = period(&mut session, &mut out);
        assert_eq!(sent, Polled::Sent { turn: 1 });
        assert_eq!(lag(&mut out), 0b111, "nobody lags any more: once");
        for player in 0..3 {
            checksum(&mut session, player, 1, 43, at + 5);
        }
        assert_eq!(period(&mut session, &mut out).0, Polled::Sent { turn: 2 });
        assert_eq!(lag(&mut out), 0, "and then no more");
        let mut bytes = [0u8; 4];
        let length = wire::encode_lag(0b100, true, &mut bytes).unwrap() as usize;
        assert_eq!(bytes, [wire::KIND_LAG, 4, 0, 1], "the kind, the slots, the flag");
        assert_eq!(wire::decode_lag(&bytes[..length]), Ok((0b100, true)));
        assert_eq!(wire::decode_lag(&[wire::KIND_LAG, 4, 0, 2]), Err(wire::Error::Range));
        assert!(wire::decode_lag(&bytes[..3]).is_err(), "cut");
    }

    /// A game set up in a lobby: the host expects its clients with their tokens, a fresh
    /// hello cannot take an expected slot, turns wait until every expected client has
    /// rejoined, and a client still missing at the start deadline is removed, everyone told
    /// why. A chat line is relayed to the others, never back to its speaker; a client hears
    /// it, and hears a removal notice, through its session.
    #[test]
    fn a_lobby_game_starts_by_rejoining() {
        let empty = Submitted { player: 0, sequence: 0, action: Action::Resign };
        let mut pending = [empty; 8];
        let host = Host::new(4, &mut pending);
        let mut session = HostSession::new(host, (1, 0b1100), Timing::ORIGINAL, 0);
        session.expect(2, 21);
        session.expect(3, 23);
        session.set_start_deadline(5_000);
        let mut out = Sent::default();
        let fresh = wire::Hello { wanted: 2, rejoin: None };
        assert_eq!(hello(&mut session, fresh, 9, &mut out), Err(SessionError::Refused), "kept");
        let back = wire::Hello { wanted: 2, rejoin: Some((2, 21)) };
        assert_eq!(hello(&mut session, back, 9, &mut out), Ok(2), "its own slot");
        assert_eq!(out.take(), [(2, wire::KIND_WELCOME, 0)], "no turn yet to resend");
        assert_eq!(session.poll(100, &mut out), Ok(Polled::Idle), "slot 3 is awaited");
        let mut line = [0u8; 16];
        let length = wire::encode_chat(0, b"hi", &mut line).unwrap() as usize;
        assert_eq!(session.receive(2, &line[..length], 200), Ok(Heard::Chat));
        session.chat(2, b"hi", &mut out).unwrap();
        assert_eq!(out.take(), [(1, wire::KIND_CHAT, 0)], "to the host's own slot only");
        assert_eq!(session.poll(5_000, &mut out), Ok(Polled::Removed { players: 0b1000 }));
        let told = [(1, wire::KIND_REMOVED, 0), (2, wire::KIND_REMOVED, 0)];
        assert_eq!(out.take(), told, "everyone connected hears it");
        assert_eq!(session.host().present(), 0b0110, "the host and the client that came");
        assert_eq!(session.poll(5_350, &mut out), Ok(Polled::Sent { turn: 0 }), "the game starts");
        let (_, mut commands) = wire::decode_turn(session.last()).unwrap();
        assert_eq!(commands.next().map(|c| (c.player, c.action)), Some((3, Action::Resign)));
        // The client's side: a rejoining session hears the chat and the notice.
        let welcome = wire::Welcome { player: 2, players: 4, token: 21 };
        let client = ClientSession::rejoin(welcome, 0);
        let mut hello_bytes = [0u8; 16];
        let length = client.hello(&mut hello_bytes) as usize;
        let decoded = wire::decode_hello(&hello_bytes[..length]).unwrap();
        assert_eq!(decoded.rejoin, Some((2, 21)), "a rejoin with the lobby's token");
        assert_eq!(client.turn(), 0, "before the game");
        let mut notice = [0u8; 3];
        wire::encode_removed(3, Removal::Absent, &mut notice).unwrap();
        assert_eq!(wire::decode_removed(&notice), Ok((3, Removal::Absent)));
    }

    /// Host migration over the session (`original_migration`): a peer elected after the host
    /// (slot 0) was lost resumes at its own client's turn 5 and waits; a returning player
    /// rejoins with its lobby token and is sent the last turn again; nothing goes out while
    /// held; the release removes the player not back and the old host, every connected player
    /// told, and the next turn resigns both on every peer.
    #[test]
    fn a_migrated_host_waits_then_resumes() {
        let empty = Submitted { player: 0, sequence: 0, action: Action::Resign };
        let mut pending = [empty; 8];
        let host = Host::resume((4, 0b1111), &mut pending, 5, 12);
        assert_eq!((host.turn(), host.lagging()), (5, 0), "turn 4 taken as answered");
        let mut last = [0u8; 64];
        let turn = wire::Turn { turn: 4, first_tick: 10, ticks: 2 };
        let length = wire::encode_turn(&turn, &[], &mut last).unwrap() as usize;
        let expected = [(2, 22), (3, 33)];
        let mut session = HostSession::migrated(
            host,
            (1, &expected, 0b0001),
            Timing::ORIGINAL,
            1_000,
            &last[..length],
        );
        let mut out = Sent::default();
        assert!(session.held());
        let fresh = wire::Hello { wanted: 2, rejoin: None };
        assert_eq!(hello(&mut session, fresh, 5, &mut out), Err(SessionError::Refused), "late");
        let back = wire::Hello { wanted: 2, rejoin: Some((2, 22)) };
        assert_eq!(hello(&mut session, back, 5, &mut out), Ok(2));
        assert_eq!(out.take(), [(2, wire::KIND_WELCOME, 0), (2, wire::KIND_TURN, 4)]);
        assert_eq!(checksum(&mut session, 2, 4, 9, 1_100), Heard::Ignored, "the old turn");
        assert_eq!(session.poll(5_000, &mut out), Ok(Polled::Idle), "held");
        assert_eq!(session.release(&mut out), 0b1001, "slot 3 and the old host");
        let told = [(1, wire::KIND_REMOVED, 0), (2, wire::KIND_REMOVED, 0)];
        assert_eq!(out.take()[..2], told, "everyone connected hears of slot 0");
        assert!(!session.held());
        assert_eq!(session.poll(5_010, &mut out), Ok(Polled::Sent { turn: 5 }), "resumed");
        let (sent, mut commands) = wire::decode_turn(session.last()).unwrap();
        assert_eq!(sent.first_tick, 12, "where the new host's world stands");
        assert_eq!(commands.next().map(|c| (c.player, c.action)), Some((0, Action::Resign)));
        assert_eq!(commands.next().map(|c| (c.player, c.action)), Some((3, Action::Resign)));
        assert_eq!(session.host().present(), 0b0110);
    }

    /// The catch-up after a migration (`HostSession::adopt`): the new host (slot 1) stands at
    /// turn 5 when slot 2 comes back having applied turn 5 from the lost host. Its copy of
    /// turn 5 is heard as missed only while held and only when it is the next turn from the
    /// host's tick; adopted, it goes to the host's own slot and to slot 3 (back already) but
    /// not back to slot 2, becomes the turn a later rejoin is sent, is taken as answered, and
    /// the host resumes at turn 6 from the tick after it. A second copy is stale.
    #[test]
    fn a_migrated_host_adopts_a_turn_it_missed() {
        let empty = Submitted { player: 0, sequence: 0, action: Action::Resign };
        let mut pending = [empty; 8];
        let host = Host::resume((4, 0b1111), &mut pending, 5, 12);
        let mut last = [0u8; 64];
        let old = wire::Turn { turn: 4, first_tick: 10, ticks: 2 };
        let length = wire::encode_turn(&old, &[], &mut last).unwrap() as usize;
        let expected = [(2, 22), (3, 33)];
        let mut session = HostSession::migrated(
            host,
            (1, &expected, 0b0001),
            Timing::ORIGINAL,
            0,
            &last[..length],
        );
        let mut out = Sent::default();
        let back =
            |player| wire::Hello { wanted: player, rejoin: Some((player, 11 * u32::from(player))) };
        assert_eq!(hello(&mut session, back(3), 5, &mut out), Ok(3));
        assert_eq!(hello(&mut session, back(2), 5, &mut out), Ok(2));
        out.take();
        let mut missed = [0u8; 64];
        let wrong = wire::Turn { turn: 5, first_tick: 13, ticks: 3 };
        let length = wire::encode_turn(&wrong, &[], &mut missed).unwrap() as usize;
        assert_eq!(session.receive(2, &missed[..length], 10), Ok(Heard::Ignored), "another tick");
        let turn = wire::Turn { turn: 5, first_tick: 12, ticks: 3 };
        let length = wire::encode_turn(&turn, &[], &mut missed).unwrap() as usize;
        let missed = &missed[..length];
        assert_eq!(session.receive(2, missed, 10), Ok(Heard::Missed { turn: 5 }));
        assert_eq!(session.adopt(2, missed, &mut out), Ok(5));
        assert_eq!(out.take(), [(1, wire::KIND_TURN, 5), (3, wire::KIND_TURN, 5)]);
        assert_eq!(session.last(), missed, "a later rejoin is sent it");
        assert_eq!((session.host().turn(), session.host().tick()), (6, 15));
        assert_eq!(session.host().lagging(), 0, "taken as answered");
        assert_eq!(session.receive(3, missed, 11), Ok(Heard::Ignored), "now stale");
        assert_eq!(checksum(&mut session, 3, 5, 9, 12), Heard::Ignored, "answers the old host's");
        assert_eq!(session.release(&mut out), 0b0001, "only the old host is missing");
        out.take();
        assert_eq!(session.poll(5_000, &mut out), Ok(Polled::Sent { turn: 6 }), "resumed");
        assert_eq!(wire::decode_turn(session.last()).unwrap().0.first_tick, 15);
        assert_eq!(session.receive(2, missed, 5_001), Ok(Heard::Ignored), "never once released");
    }

    /// Votes: with two players the client is out whatever it reported; with four, a two-two
    /// tie goes to the host's value; the majority wins otherwise.
    #[test]
    fn the_vote_follows_the_original() {
        let empty = Submitted { player: 0, sequence: 0, action: Action::Resign };
        let cases: [(&[u64], u32); 4] = [
            (&[1, 2], 0b10),
            (&[1, 1, 2, 2], 0b1100),
            (&[1, 2, 2, 2], 0b0001),
            (&[1, 2, 3], 0b0110),
        ];
        for (values, removed) in cases {
            let mut pending = [empty; 4];
            let players = u8::try_from(values.len()).unwrap();
            let mut host = Host::new(players, &mut pending);
            host.set_vote_from(0);
            let mut out = [0u8; 64];
            host.send(1, &mut out).unwrap();
            for (player, value) in (0u8..).zip(values) {
                host.checksum(player, 0, *value).unwrap();
            }
            assert_eq!(host.removed(), removed, "{values:?}");
            assert_eq!(host.present(), ((1 << players) - 1) & !removed);
        }
    }
}
