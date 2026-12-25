//! Lockstep play: a host, clients and replays, as the original plays (`notes/world.md` 6.2).
//!
//! The original's host (`NESynchronousServer`) gathers every player's commands and broadcasts
//! **communications ticks**: each grants a number of physics ticks and carries the commands to
//! apply first. A client runs only the ticks it has been granted, so a late message stalls it
//! rather than letting it run ahead, and after each communications tick it sends the host a
//! checksum of its world. The host compares them: the first communications tick where two
//! clients disagree is a desync.
//!
//! This crate is that protocol, with our own wire format. It is a pair of state machines with
//! no I/O: the caller moves the bytes ([`wire`]) over whatever transport it has, as long as
//! each link delivers in order (TCP in `cargo play`; the original sends RC4-wrapped UDP
//! datagrams with its own guaranteed delivery, `notes/network_transport.md`). A **replay** is
//! just the host's
//! stream of communications ticks with the agreed checksums ([`replay`]): feeding it to a
//! client reproduces the game, and checks itself.
//!
//! Deterministic: `no_std`, no allocation; bad bytes from the network are errors, never
//! panics.
//!
//! # Modules
//!
//! The crate root holds the host ([`Host`]), the client ([`Client`]) and [`Players`], what a
//! peer runs inside each tick besides the world.
//!
//! - `lobby`: the setup shared before a game: seats, revisions, requests, chat and the start.
//! - `lobby_file`: the lobby's scenario or saved game: the offer, whether a guest's copy is it,
//!   the fetch in chunks with its hash, and the download's percent.
//! - `link`: keeping a connection: silence timeouts, retries, waiting for a reconnect.
//! - `original`: the original's datagram layer: RC4-sealed UDP and LAN discovery.
//! - `original_capture`: packet captures of the original's games (pcap, pcapng) and the link,
//!   IPv4 and UDP or TCP headers around each payload; a writer for tests.
//! - `original_chat`: who hears an in-game chat line: chat types and custom recipients.
//! - `original_civilization`: the civilization request (0x7e) as the host reads it, and its
//!   answer (0x7f).
//! - `original_client`: a synthetic original client, the test double for the puppet host.
//! - `original_diplomacy`: the original's stance, tribute, stockpile and resign messages as
//!   the port's actions.
//! - `original_encode`: the port's actions as the original's game messages.
//! - `original_engine`: the original's engine messages inside a datagram.
//! - `original_feed`: the one executor of a game in the original's format: a communications
//!   tick's checksum, rate, inputs in the order sent, and physics ticks, run on the world.
//! - `original_game`: the original's game messages inside a communications tick.
//! - `original_guest`: the port as a client of an original host: joining, ticks and answers.
//! - `original_guest_map`: a random-map game an original host starts, as the agreed game
//!   (`game::agreed`) of the options, the blocks and the seed.
//! - `original_guest_migration`: the port as a client when the original host drops: the
//!   silence that loses it, the election's timing and the reconnection.
//! - `original_guest_orders`: the port's own orders to an original host, within the
//!   client's rate limit.
//! - `original_host`: the puppet host that drives an original client tick by tick.
//! - `original_join`: joining a game the original's way.
//! - `original_kick`: removing a person before the game (the setup screen's kick, a leave or
//!   a boot while loading, the host leaving) and what each 0x23 result tells the client.
//! - `original_lobby`: the original's lobby and start messages.
//! - `original_lobby_change`: one option or one field of a player's block, applied to them.
//! - `original_messages`: every game message's fields as the original writes and reads them.
//! - `original_migration`: host migration (the election, the new host's wait for reconnections
//!   and the resume) and the lobby's ping grades.
//! - `original_orders`: the original's game messages as the port's actions.
//! - `original_orders::decode`: each order message's fields read for a selected unit or the
//!   whole message, the members' marks and the clicks' points.
//! - `original_orders::swaps`: the selections and saved groups following the world's unit
//!   swaps (`EEPlayer::ReplaceUnitsInGroups`).
//! - `original_server`: the port as the original's host of a game: joins matched to the room's
//!   blocks, the loading, the slots and the start, and the inputs ordered into ticks.
//! - `original_server_game`: the host's running game: the send period and its lag handling,
//!   the checksum vote, pauses, leaving and booting, and a migrated host's wait and resume.
//! - `original_save`: the network save: the host's load or save request (0x64), every peer's
//!   part in it, and the answer (0x9a) a peer sends once its copy is saved.
//! - `original_selection`: the original's packed unit ids, the payload of its multi-unit
//!   selection messages.
//! - `original_replay_host`: a host that plays a recorded game's ticks back to a fresh original
//!   client, for its checksums and its out-of-sync dump at any tick.
//! - `original_room`: the original's LAN room: the options and slots it agrees, its messages,
//!   the connecting phase and the hand-over to the game's options and blocks.
//! - `original_room::saved`: a saved game chosen in the room: the seated people keep their
//!   saved blocks by name, the rest take the others, absent people kept under their names.
//! - `original_won`: the WON LAN lobby: its version, the lobby connection's frames and
//!   messages, the game room's messages, and the host that seats joiners and starts the game.
//! - `original_transfer`: the room's game file between machines: whether a joiner's copy is
//!   the host's, the download's progress in the joiner's row.
//! - `original_vote`: the host's vote on an edict: proposals, votes and the result.
//! - `original_won_join`: joining a WON LAN game the original hosts: the browser's list, the
//!   lobby join, the room join with the version claimed, the room and its Start.
//! - `pace`: the host's turn timing, as the original's server tunes it.
//! - `replay`: replays, the host's communications ticks with the agreed checksums.
//! - `replay_network`: what a replay keeps of a game over the original's protocol: each thing the
//!   network made the peer's game do, and its run on a world again.
//! - `session`: the host's and a client's side of a game over connections.
//! - `wire`: the port's own messages, as bytes.

#![no_std]

#[cfg(test)]
mod fuzz;
pub mod link;
pub mod lobby;
pub mod lobby_file;
#[cfg(test)]
mod lobby_tests;
pub mod original;
pub mod original_capture;
pub mod original_chat;
pub mod original_civilization;
pub mod original_client;
#[cfg(test)]
mod original_client_tests;
pub mod original_diplomacy;
pub mod original_encode;
pub mod original_engine;
pub mod original_feed;
pub mod original_game;
pub mod original_guest;
pub mod original_guest_map;
pub mod original_guest_migration;
pub mod original_guest_orders;
#[cfg(test)]
mod original_guest_tests;
pub mod original_host;
pub mod original_join;
pub mod original_kick;
#[cfg(test)]
mod original_kick_tests;
pub mod original_lobby;
pub mod original_lobby_change;
pub mod original_messages;
pub mod original_migration;
pub mod original_orders;
pub mod original_replay_host;
pub mod original_room;
pub mod original_save;
pub mod original_selection;
pub mod original_server;
pub mod original_server_game;
#[cfg(test)]
mod original_server_game_tests;
#[cfg(test)]
mod original_server_tests;
pub mod original_transfer;
pub mod original_vote;
#[cfg(test)]
mod original_vote_tests;
pub mod original_won;
pub mod original_won_join;
#[cfg(test)]
mod original_won_noise_tests;
pub mod pace;
pub mod replay;
pub mod replay_network;
pub mod session;
pub mod wire;

use game::command::{Action, Command};
use game::participants::Asked;
use game::world::PLAYER_COUNT_MAX;

/// Physics ticks one communications tick grants, at most.
pub const TICKS_PER_TURN_MAX: u8 = 16;
/// Commands one communications tick carries, at most; more wait for the next.
pub const COMMANDS_PER_TURN_MAX: u32 = 64;
/// How many communications ticks of checksums the host keeps waiting for.
pub const CHECKSUM_WINDOW: u32 = 32;
/// The first communications tick whose checksums are voted on: the original's server asks for
/// checksums from CT 40 on, one every CT (`notes/network_messages.md` 4.1, `+0x184` and
/// `+0x180`). Earlier disagreements are still reported ([`Host::desync`]), but nobody is removed.
pub const VOTE_FIRST_TURN: u32 = 40;

const _: () = assert!(PLAYER_COUNT_MAX <= 32, "players fit a u32 mask");

const _: () = assert!(COMMANDS_PER_TURN_MAX as usize <= game::command::PENDING_COMMANDS_MAX);

/// A command a player sent the host, not yet in a communications tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Submitted {
    pub player: u8,
    pub sequence: u32,
    pub action: Action,
}

/// The host: orders commands into communications ticks and compares the clients' checksums.
#[derive(Debug)]
pub struct Host<'a> {
    players: u8,
    /// The next communications tick to send, and the first physics tick it grants.
    turn: u32,
    tick: u32,
    pending: &'a mut [Submitted],
    pending_count: u32,
    /// Per turn slot (`turn % CHECKSUM_WINDOW`): the turn it holds and each player's checksum.
    checksums: [(u32, [Option<u64>; PLAYER_COUNT_MAX]); CHECKSUM_WINDOW as usize],
    /// The last turn every player has reported.
    agreed: Option<u32>,
    desync: Option<u32>,
    /// Players who left; their checksums are no longer awaited.
    left: [bool; PLAYER_COUNT_MAX],
    /// Players whose resignation goes into the next communications tick, one bit each.
    resigning: u32,
    /// Players removed by a checksum vote, one bit each.
    removed: u32,
    /// The first turn whose checksums are voted on.
    vote_from: u32,
    /// The first turn this host sent: answers to turns before it went to a host since lost.
    first_turn: u32,
    /// The physics tick the game's first turn grants from: 0, or a saved game's clock.
    start_tick: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostError {
    /// A message from a player that is not in the game.
    NoSuchPlayer,
    /// The pending storage is full: the command is dropped, as a full queue drops it.
    Full,
    /// A checksum for a turn not sent yet, or too old to compare.
    BadTurn,
    /// The output buffer cannot hold the message.
    Small,
}

impl<'a> Host<'a> {
    pub fn new(players: u8, pending: &'a mut [Submitted]) -> Host<'a> {
        assert!(players >= 1 && usize::from(players) <= PLAYER_COUNT_MAX);
        assert!(!pending.is_empty());
        assert!(pending.len() <= u32::MAX as usize, "counted in u32");
        let empty = (u32::MAX, [None; PLAYER_COUNT_MAX]);
        Host {
            players,
            turn: 0,
            tick: 0,
            pending,
            pending_count: 0,
            checksums: [empty; CHECKSUM_WINDOW as usize],
            agreed: None,
            desync: None,
            left: [false; PLAYER_COUNT_MAX],
            resigning: 0,
            removed: 0,
            vote_from: VOTE_FIRST_TURN,
            first_turn: 0,
            start_tick: 0,
        }
    }

    /// A game that starts where a saved game's world stands: the first turn grants from
    /// `tick`, the clock the save restored, so every client, whose world stands there too, runs
    /// it (`Client::apply` requires the turn to start at its world's tick) **[port: the port's
    /// turns name the tick they start at; the original's count ticks from the loaded clock]**.
    pub fn start_at(&mut self, tick: u32) {
        assert_eq!(self.turn, 0, "before the first turn");
        assert_eq!(self.pending_count, 0, "nothing ordered yet");
        self.tick = tick;
        self.start_tick = tick;
        assert_eq!(self.tick(), tick, "the first turn's tick");
    }

    /// A host that takes over a game after its host was lost (`original_migration`): the next
    /// turn is `turn`, granting from `tick`, which the new host's own client stands at; only
    /// `present` (one bit each) are in the game. The turn before is taken as answered, so the
    /// new host does not wait for answers sent to the old one, and checksums are voted on from
    /// the original's first voted turn or `turn`, whichever is later: the new host's server
    /// starts voting at communications tick 40 (`NESynchronousServer` 10053460 sets `+0x184`
    /// to 0x28), asks for checksums only once its counter (`+0x190`) reaches that (`Send`
    /// 10055d2e), and the migration builds it with the counter the old game stood at
    /// (`EEAServerMigration::Execute` 0040529a passing `DAT_00919774+0x80` to `EEServer`'s
    /// constructor 004c2536) **[sure]**.
    pub fn resume(
        (players, present): (u8, u32),
        pending: &'a mut [Submitted],
        turn: u32,
        tick: u32,
    ) -> Host<'a> {
        let mut host = Host::new(players, pending);
        assert!(tick >= turn, "every turn granted a tick");
        assert_eq!(present >> players, 0, "only players are present");
        for player in 0..players {
            host.left[usize::from(player)] = present & (1 << player) == 0;
        }
        host.turn = turn;
        host.first_turn = turn;
        host.tick = tick;
        host.start_tick = if turn == 0 { tick } else { 0 };
        host.vote_from = VOTE_FIRST_TURN.max(turn);
        if let Some(last) = turn.checked_sub(1) {
            let answered = core::array::from_fn(|p| (present & (1 << p) != 0).then_some(0));
            host.checksums[index(last % CHECKSUM_WINDOW)] = (last, answered);
            host.agreed = Some(last);
        }
        assert_eq!(host.present(), present, "the players given");
        assert_eq!(host.lagging(), 0, "nobody owes the old host's turn");
        host
    }

    /// A resumed host takes `turn`, which the lost host sent and a returning player applied
    /// but this host's own client never received, as its own (`session::HostSession::adopt`):
    /// it must be the next turn, granting from the tick this host stands at. Like the turn
    /// before a resume it is taken as answered, since the answers went to the lost host, so
    /// checksums are voted on from the turn after it. **[port: the original has no catch-up,
    /// `notes/network_messages.md` 7.3.1.]**
    pub fn adopt(&mut self, turn: &wire::Turn) -> Result<(), HostError> {
        let fits = turn.turn == self.turn && turn.first_tick == self.tick;
        if !fits || !(1..=TICKS_PER_TURN_MAX).contains(&turn.ticks) {
            return Err(HostError::BadTurn);
        }
        let left = self.left;
        let answered = core::array::from_fn(|p| (!left[p]).then_some(0));
        self.checksums[index(turn.turn % CHECKSUM_WINDOW)] = (turn.turn, answered);
        self.agreed = Some(turn.turn);
        self.turn += 1;
        self.tick += u32::from(turn.ticks);
        self.first_turn = self.turn;
        self.vote_from = self.vote_from.max(self.turn);
        assert_eq!(self.lagging(), 0, "nobody owes the adopted turn");
        assert!(self.tick >= self.turn, "every turn grants a tick");
        Ok(())
    }

    /// Votes on checksums from `turn` on rather than from [`VOTE_FIRST_TURN`] (tests, and games
    /// too short to reach it).
    pub fn set_vote_from(&mut self, turn: u32) {
        assert!(turn < u32::MAX, "a turn that can be reached");
        assert_eq!(self.removed, 0, "set before anyone is voted out");
        self.vote_from = turn;
        assert_eq!(self.vote_from, turn);
    }

    /// An empty slot, before the game starts: nobody plays it, so nothing is awaited from it,
    /// and nothing resigns.
    pub fn vacate(&mut self, player: u8) -> Result<(), HostError> {
        if player >= self.players || self.left[usize::from(player)] {
            return Err(HostError::NoSuchPlayer);
        }
        if self.turn > 0 {
            return Err(HostError::BadTurn);
        }
        self.left[usize::from(player)] = true;
        assert!(self.left[usize::from(player)], "vacated");
        assert_eq!(self.pending_count, 0, "nobody has played yet");
        assert_eq!(self.resigning & (1 << player), 0, "an empty slot does not resign");
        Ok(())
    }

    /// A player's command arrived; it goes into the next communications tick sent.
    pub fn submit(&mut self, submitted: Submitted) -> Result<(), HostError> {
        if submitted.player >= self.players || self.left[usize::from(submitted.player)] {
            return Err(HostError::NoSuchPlayer);
        }
        let slot = self.pending.get_mut(index(self.pending_count)).ok_or(HostError::Full)?;
        *slot = submitted;
        self.pending_count += 1;
        assert_eq!(self.pending[index(self.pending_count - 1)], submitted);
        assert!(index(self.pending_count) <= self.pending.len());
        Ok(())
    }

    /// Whether every client is close enough behind to send another turn: no more than `lead`
    /// turns may be unconfirmed (the host's flow control; a client that falls behind stalls
    /// everyone, as in the original).
    pub fn may_send(&self, lead: u32) -> bool {
        let confirmed = self.agreed.map_or(0, |turn| turn + 1);
        assert!(confirmed <= self.turn);
        assert!(lead < CHECKSUM_WINDOW, "the window holds every unconfirmed turn");
        self.turn - confirmed <= lead
    }

    /// Sends the next communications tick: `ticks` physics ticks, carrying the oldest pending
    /// commands (in arrival order), each scheduled for the turn's first tick. Writes the
    /// message into `out` and returns its length.
    pub fn send(&mut self, ticks: u8, out: &mut [u8]) -> Result<u32, HostError> {
        assert!((1..=TICKS_PER_TURN_MAX).contains(&ticks));
        let mut commands = [wire::EMPTY_COMMAND; COMMANDS_PER_TURN_MAX as usize];
        let (count, taken) = self.pack(&mut commands);
        let turn = wire::Turn { turn: self.turn, first_tick: self.tick, ticks };
        let length =
            wire::encode_turn(&turn, &commands[..index(count)], out).ok_or(HostError::Small)?;
        self.pending.copy_within(index(taken)..index(self.pending_count), 0);
        self.pending_count -= taken;
        self.resigning = 0;
        assert!(index(self.pending_count) < self.pending.len() || taken == 0);
        self.checksums[index(self.turn % CHECKSUM_WINDOW)] = (self.turn, [None; PLAYER_COUNT_MAX]);
        self.turn += 1;
        self.tick += u32::from(ticks);
        assert!(length > 0);
        assert!(self.tick >= self.turn, "every turn grants a tick");
        Ok(length)
    }

    /// The next turn's commands: the resignations first (players who left or were voted out,
    /// in slot order), then the oldest pending commands in arrival order. Returns how many
    /// commands there are and how many of them came from the pending storage.
    fn pack(&self, commands: &mut [Command; COMMANDS_PER_TURN_MAX as usize]) -> (u32, u32) {
        let resigns = self.resigning.count_ones();
        assert!(resigns <= u32::from(self.players), "only players resign");
        let taken = self.pending_count.min(COMMANDS_PER_TURN_MAX - resigns);
        let leaving = (0..self.players).filter(|p| self.resigning & (1 << p) != 0);
        let resignations = leaving.map(|player| Submitted {
            player,
            // A sequence the player's own counter never reaches, so it is never a duplicate.
            sequence: u32::MAX,
            action: Action::Resign,
        });
        let queued = self.pending[..index(taken)].iter().copied();
        for (slot, submitted) in commands.iter_mut().zip(resignations.chain(queued)) {
            *slot = Command {
                tick: self.tick,
                player: submitted.player,
                sequence: submitted.sequence,
                action: submitted.action,
            };
        }
        let count = resigns + taken;
        assert!(count <= COMMANDS_PER_TURN_MAX, "a turn's commands fit");
        assert!(resigns == 0 || commands[0].action == Action::Resign, "resignations first");
        assert!(taken <= self.pending_count, "only pending commands are taken");
        (count, taken)
    }

    /// A client's checksum after `turn`. When every player has reported a turn, the host
    /// compares them; the first turn where they differ is the desync.
    pub fn checksum(&mut self, player: u8, turn: u32, value: u64) -> Result<(), HostError> {
        if player >= self.players || self.left[usize::from(player)] {
            return Err(HostError::NoSuchPlayer);
        }
        let slot = &mut self.checksums[index(turn % CHECKSUM_WINDOW)];
        if turn >= self.turn || turn < self.first_turn || slot.0 != turn {
            return Err(HostError::BadTurn);
        }
        slot.1[usize::from(player)] = Some(value);
        assert_eq!(slot.0, turn);
        let left = self.left;
        assert!(!left[usize::from(player)], "a present player reported");
        let present = |(p, _): &(usize, &Option<u64>)| !left[*p];
        let reported = slot.1[..usize::from(self.players)].iter().enumerate().filter(present);
        if reported.clone().all(|(_, r)| r.is_some()) {
            let first = reported.clone().next().map_or(Some(value), |(_, r)| *r);
            let disagree = reported.clone().any(|(_, r)| *r != first);
            if self.desync.is_none() && disagree {
                self.desync = Some(turn);
            }
            self.agreed = Some(self.agreed.map_or(turn, |a| a.max(turn)));
            if disagree && turn >= self.vote_from {
                self.vote(turn);
            }
        }
        assert!(self.agreed.is_none_or(|a| a < self.turn));
        Ok(())
    }

    /// Every present player reported `turn` and they disagree: the original's vote
    /// (`notes/network_messages.md` 4.5, `LogChecksumResponse`). With two players, every one
    /// but the host is out of sync; otherwise the value most players reported wins, a tie
    /// going to the host's value, and everyone who reported another is out of sync. The losers
    /// are removed: they resign in the next turn and are no longer heard. The host is the
    /// lowest slot still playing (slot 0 while its own player is in the game).
    fn vote(&mut self, turn: u32) {
        let slot = self.checksums[index(turn % CHECKSUM_WINDOW)];
        assert_eq!(slot.0, turn, "the turn's own reports");
        let present: [bool; PLAYER_COUNT_MAX] =
            core::array::from_fn(|p| p < usize::from(self.players) && !self.left[p]);
        let count = present.iter().filter(|p| **p).count();
        let Some(host) = present.iter().position(|p| *p) else { return };
        let votes = |p: usize| {
            (0..PLAYER_COUNT_MAX).filter(|q| present[*q] && slot.1[*q] == slot.1[p]).count()
        };
        let winner = if count == 2 {
            host
        } else {
            // The first present player with the most votes: the host's when it is tied.
            let most = (0..PLAYER_COUNT_MAX).filter(|p| present[*p]).map(votes);
            let most = most.max().unwrap_or(0);
            (0..PLAYER_COUNT_MAX).find(|p| present[*p] && votes(*p) == most).unwrap_or(host)
        };
        for loser in (0..PLAYER_COUNT_MAX).filter(|p| present[*p] && slot.1[*p] != slot.1[winner]) {
            let bit = 1u32 << loser;
            self.left[loser] = true;
            self.resigning |= bit;
            self.removed |= bit;
        }
        assert!(count >= 2, "one player cannot disagree");
        assert!(!self.left[winner], "the winning value's players stay");
        assert!(self.removed != 0, "a disagreement removes someone");
    }

    /// Players removed by a checksum vote so far, one bit each.
    pub fn removed(&self) -> u32 {
        assert_eq!(self.removed >> self.players, 0, "only players are removed");
        let gone =
            (0..self.players).all(|p| self.removed & (1 << p) == 0 || self.left[usize::from(p)]);
        assert!(gone, "the removed have left");
        assert!(self.removed == 0 || self.desync.is_some(), "only a disagreement removes");
        self.removed
    }

    /// Present players that have not reported the last turn sent, one bit each: the clients
    /// that have not acknowledged it (the original pairs a CT with its response).
    pub fn lagging(&self) -> u32 {
        let Some(last) = self.turn.checked_sub(1) else { return 0 };
        let slot = &self.checksums[index(last % CHECKSUM_WINDOW)];
        assert_eq!(slot.0, last, "the last turn's slot is its own");
        let silent = (0..self.players)
            .filter(|p| !self.left[usize::from(*p)] && slot.1[usize::from(*p)].is_none());
        let mask = silent.fold(0u32, |mask, p| mask | (1 << p));
        assert_eq!(mask >> self.players, 0, "only players lag");
        assert_eq!(mask & self.resigning & !self.removed, 0, "a player who left is not awaited");
        mask
    }

    /// Players still in the game, one bit each.
    pub fn present(&self) -> u32 {
        let here = (0..self.players).filter(|p| !self.left[usize::from(*p)]);
        let mask = here.fold(0u32, |mask, p| mask | (1 << p));
        assert_eq!(mask >> self.players, 0, "only players are present");
        assert_eq!(mask & self.removed, 0, "the removed are gone");
        assert_eq!(mask & self.resigning, 0, "those resigning are gone");
        mask
    }

    pub fn players(&self) -> u8 {
        assert!(self.players >= 1, "a game has a player");
        assert!(usize::from(self.players) <= PLAYER_COUNT_MAX, "slots of the game");
        self.players
    }

    /// The checksum every player reported for `turn`, once they all have and agree.
    pub fn agreed_checksum(&self, turn: u32) -> Option<u64> {
        let slot = &self.checksums[index(turn % CHECKSUM_WINDOW)];
        let present = |(p, _): &(usize, &Option<u64>)| !self.left[*p];
        let mut reported = slot.1[..usize::from(self.players)].iter().enumerate().filter(present);
        let first = reported.clone().next()?.1.as_ref().copied()?;
        let agreed = slot.0 == turn && reported.all(|(_, r)| *r == Some(first));
        assert!(!agreed || self.left.iter().filter(|l| !**l).count() > 0, "someone reported");
        assert!(!agreed || turn < self.turn, "only sent turns are agreed");
        agreed.then_some(first)
    }

    /// `player` left the game (its connection closed): its resignation goes into the next
    /// communications tick, so every peer applies it on the same tick, and its checksums are no
    /// longer awaited. Its later messages are refused. The original broadcasts `RemovePlayer`
    /// (0x2b, `notes/network_transport.md` 7, likely); resigning in a turn is the port's way to
    /// remove a player on every peer at one tick.
    pub fn leave(&mut self, player: u8) -> Result<(), HostError> {
        if player >= self.players || self.left[usize::from(player)] {
            return Err(HostError::NoSuchPlayer);
        }
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a slot");
        self.left[usize::from(player)] = true;
        self.resigning |= 1 << player;
        assert!(self.left[usize::from(player)], "marked as gone");
        assert_ne!(self.resigning & (1 << player), 0, "the resignation goes out next");
        Ok(())
    }

    /// The first communications tick where clients disagreed, if any.
    pub fn desync(&self) -> Option<u32> {
        assert!(self.desync.is_none_or(|d| d < self.turn));
        assert!(self.desync.is_none() || self.players > 1, "one player cannot disagree");
        self.desync
    }

    pub fn turn(&self) -> u32 {
        assert!(self.tick >= self.turn, "every turn grants a tick");
        assert!(self.agreed.is_none_or(|a| a < self.turn));
        self.turn
    }

    /// The first physics tick the next turn grants.
    pub fn tick(&self) -> u32 {
        assert!(self.tick >= self.turn, "every turn grants a tick");
        assert!(self.turn > 0 || self.tick == self.start_tick, "nothing granted before the first");
        self.tick
    }
}

/// A client: applies the host's communications ticks in order and runs what they grant.
/// What a peer runs inside each physics tick besides the world, where the original runs its
/// computer player and triggers (`World::step_with`), and the checksum it sends the host.
pub trait Players {
    fn think(&mut self, world: &mut game::world::World<'_>);
    fn checksum(&self, world: &game::world::World<'_>) -> u64;

    /// The person skipped something with Escape, between two ticks: what a replay recorded
    /// ([`replay::Record::Skipped`]), done to the triggers again. Nothing without any.
    fn skip(&mut self, world: &mut game::world::World<'_>, skipped: replay::Skipped) {
        assert!(world.player_count() >= 1, "the world's slot plays at least");
        assert!(replay::Skipped::of(skipped.kind()) == Some(skipped), "a recorded kind");
    }
}

/// No computer players: the world's own checksum.
impl Players for () {
    fn think(&mut self, world: &mut game::world::World<'_>) {
        assert!(
            world.tick() > 0 || world.asked() != Asked::Pass,
            "inside a tick, the clock has advanced"
        );
        assert!(world.player_count() >= 1, "the world's slot plays at least");
    }
    fn checksum(&self, world: &game::world::World<'_>) -> u64 {
        let checksum = world.checksum();
        assert_ne!(checksum, 0, "an FNV digest of real state");
        assert!(world.player_count() >= 1, "a world with players");
        checksum
    }
}

/// The computer players: one thinks in each tick when due, and their state joins the checksum.
impl Players for game::computer::Computers<'_> {
    fn think(&mut self, world: &mut game::world::World<'_>) {
        let tick = world.tick();
        assert!(tick > 0 || world.asked() != Asked::Pass, "inside a tick, the clock has advanced");
        self.step(world);
        assert_eq!(world.tick(), tick, "a computer player does not step the world");
    }
    fn checksum(&self, world: &game::world::World<'_>) -> u64 {
        let world_sum = world.checksum();
        let checksum = self.hash(world_sum);
        assert_ne!(world_sum, 0, "an FNV digest of real state");
        assert_ne!(checksum, world_sum, "the computer players' state folds in");
        checksum
    }
}

/// What a scenario runs in each tick besides the world: its computer players, then its
/// triggers, as the original orders them (`notes/parity.md` 5.3), either absent when the game
/// has none. The triggers' events (messages, cinematics, victory) go to `events`, for the
/// presentation; they never feed back. The checksum folds in the triggers' state, then the
/// computer players', so a game without triggers sums as the computer players alone do.
#[allow(missing_debug_implementations, reason = "it lends a callback, which has no Debug")]
pub struct Scenario<'p, 'c, 't> {
    pub computers: Option<&'p mut game::computer::Computers<'c>>,
    pub triggers: Option<&'p mut game::triggers::Triggers<'t>>,
    pub events: Option<&'p mut dyn FnMut(game::triggers::Event)>,
}

impl Players for Scenario<'_, '_, '_> {
    fn skip(&mut self, world: &mut game::world::World<'_>, skipped: replay::Skipped) {
        let tick = world.tick();
        let Some(triggers) = self.triggers.as_deref_mut() else { return };
        match skipped {
            replay::Skipped::Cinematic => triggers.end_cinematic(world),
            replay::Skipped::Message => _ = triggers.skip_dialog(),
        }
        assert_eq!(world.tick(), tick, "a skip moves no time");
        assert!(world.player_count() >= 1, "the world's slot plays at least");
    }
    fn think(&mut self, world: &mut game::world::World<'_>) {
        let (tick, players) = (world.tick(), world.player_count());
        assert!(tick > 0 || world.asked() != Asked::Pass, "inside a tick, the clock has advanced");
        if let Some(computers) = self.computers.as_deref_mut() {
            world.mark(game::probe::Section::Computers, true);
            computers.step(world);
            world.mark(game::probe::Section::Computers, false);
        }
        // The trigger pass is the tick's own (`game::participants`).
        if world.asked() != Asked::Pass {
            return;
        }
        if let Some(triggers) = self.triggers.as_deref_mut() {
            let clock = triggers.clock_ms();
            world.mark(game::probe::Section::Triggers, true);
            match self.events.as_deref_mut() {
                Some(events) => triggers.step(world, events),
                None => triggers.step(world, &mut |_| {}),
            }
            world.mark(game::probe::Section::Triggers, false);
            assert!(triggers.clock_ms() > clock, "the scenario clock counts every tick");
        }
        assert_eq!(world.tick(), tick, "neither computer players nor triggers step the world");
        assert_eq!(world.player_count(), players, "the game's players are fixed");
    }
    fn checksum(&self, world: &game::world::World<'_>) -> u64 {
        let world_sum = world.checksum();
        let with_triggers = self.triggers.as_deref().map_or(world_sum, |t| t.hash(world_sum));
        let checksum = self.computers.as_deref().map_or(with_triggers, |c| c.hash(with_triggers));
        assert_ne!(world_sum, 0, "an FNV digest of real state");
        assert!(self.triggers.is_some() || with_triggers == world_sum, "nothing folded in");
        assert!(self.computers.is_some() || checksum == with_triggers, "nothing folded in");
        checksum
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Client {
    pub player: u8,
    /// The next turn expected.
    turn: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientError {
    Wire(wire::Error),
    /// A turn already applied: a resend, or a duplicate.
    Stale {
        turn: u32,
    },
    /// A turn out of order: the link must deliver in order.
    OutOfOrder {
        expected: u32,
        got: u32,
    },
    /// The turn's first tick is not where the world is.
    WrongTick {
        world: u32,
        turn: u32,
    },
}

impl Client {
    pub fn new(player: u8) -> Client {
        assert!(usize::from(player) < PLAYER_COUNT_MAX);
        let client = Client { player, turn: 0 };
        assert_eq!(client.turn, 0);
        client
    }

    /// Applies a communications tick from the host to `world`: its commands are queued (a
    /// command the world refuses is refused on every peer alike) and its ticks run, `players`
    /// thinking inside each. Returns the turn number, after which the caller sends
    /// [`wire::encode_checksum`] of `players.checksum`.
    pub fn apply(
        &mut self,
        bytes: &[u8],
        world: &mut game::world::World<'_>,
        players: &mut dyn Players,
    ) -> Result<u32, ClientError> {
        let (turn, commands) = wire::decode_turn(bytes).map_err(ClientError::Wire)?;
        if turn.turn < self.turn {
            return Err(ClientError::Stale { turn: turn.turn });
        }
        if turn.turn != self.turn {
            return Err(ClientError::OutOfOrder { expected: self.turn, got: turn.turn });
        }
        if turn.first_tick != world.tick() {
            return Err(ClientError::WrongTick { world: world.tick(), turn: turn.first_tick });
        }
        assert_eq!(turn.turn, self.turn, "the turn expected");
        assert_eq!(turn.first_tick, world.tick(), "the turn starts where the world stands");
        for command in commands {
            let _ = world.submit(command);
        }
        for _ in 0..turn.ticks {
            let before = world.tick();
            world.step_with(&mut |w| players.think(w));
            assert_eq!(world.tick(), before + 1, "a granted tick runs once");
        }
        self.turn += 1;
        assert_eq!(world.tick(), turn.first_tick + u32::from(turn.ticks));
        assert_eq!(self.turn, turn.turn + 1);
        Ok(turn.turn)
    }

    pub fn turn(&self) -> u32 {
        assert!(usize::from(self.player) < PLAYER_COUNT_MAX);
        assert!(self.turn < u32::MAX, "turns are counted");
        self.turn
    }
}

fn index(value: u32) -> usize {
    const _: () = assert!(usize::BITS >= 32);
    let converted = usize::try_from(value).expect("usize holds u32");
    assert_eq!(u32::try_from(converted), Ok(value));
    converted
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// A player who leaves: its resignation goes out in the next turn, the turns after agree on
    /// the remaining player's checksum alone, and its later messages and a second leave are
    /// refused.
    #[test]
    fn a_player_leaves() {
        let empty = Submitted { player: 0, sequence: 0, action: Action::Resign };
        let mut pending = [empty; 8];
        let mut host = Host::new(2, &mut pending);
        let mut out = [0u8; 512];
        host.send(1, &mut out).unwrap();
        host.leave(1).unwrap();
        let length = host.send(1, &mut out).unwrap();
        let (turn, commands) = wire::decode_turn(&out[..length as usize]).unwrap();
        let sent: [Option<Command>; 2] = {
            let mut sent = [None; 2];
            for (slot, command) in sent.iter_mut().zip(commands) {
                *slot = Some(command);
            }
            sent
        };
        assert_eq!(turn.turn, 1, "the next turn");
        let resign = sent[0].unwrap();
        assert_eq!((resign.player, resign.action), (1, Action::Resign), "the leaver resigns");
        assert!(sent[1].is_none(), "nothing else");
        host.checksum(0, 1, 42).unwrap();
        assert_eq!(host.agreed_checksum(1), Some(42), "one player agrees with itself");
        assert_eq!(host.checksum(1, 1, 7), Err(HostError::NoSuchPlayer), "gone");
        let late = Submitted { player: 1, sequence: 3, action: Action::Resign };
        assert_eq!(host.submit(late), Err(HostError::NoSuchPlayer), "gone");
        assert_eq!(host.leave(1), Err(HostError::NoSuchPlayer), "already gone");
        assert_eq!(host.desync(), None, "no disagreement");
    }

    const NONE: Submitted = Submitted { player: 0, sequence: 0, action: Action::Resign };

    fn mv(player: u8, sequence: u32) -> Submitted {
        Submitted { player, sequence, action: Action::Move { unit: sequence, goal: (1, 2) } }
    }

    /// Reads the turn `host` just sent into `out`.
    fn read(out: &[u8], length: u32) -> (wire::Turn, std::vec::Vec<Command>) {
        let (turn, commands) = wire::decode_turn(&out[..length as usize]).unwrap();
        (turn, commands.collect())
    }

    /// A host sends consecutive turns, each granting the ticks asked, the first tick running
    /// on from the turn before; commands go out in arrival order, each scheduled for the
    /// turn's first tick, and a turn holds at most [`COMMANDS_PER_TURN_MAX`] with the rest
    /// waiting for the next.
    #[test]
    fn turns_run_on_and_carry_commands_in_order() {
        let mut pending = [NONE; 100];
        let mut host = Host::new(2, &mut pending);
        let mut out = [0u8; 4096];
        assert_eq!((host.turn(), host.tick()), (0, 0));
        for n in 0..70 {
            host.submit(mv(u8::try_from(n % 2).unwrap(), n)).unwrap();
        }
        let length = host.send(3, &mut out).unwrap();
        let (turn, commands) = read(&out, length);
        assert_eq!(turn, wire::Turn { turn: 0, first_tick: 0, ticks: 3 });
        assert_eq!(commands.len(), COMMANDS_PER_TURN_MAX as usize);
        assert!((0..).zip(&commands).all(|(n, c)| c.sequence == n && c.tick == 0));
        let length = host.send(5, &mut out).unwrap();
        let (turn, commands) = read(&out, length);
        assert_eq!(turn, wire::Turn { turn: 1, first_tick: 3, ticks: 5 });
        let sequences: std::vec::Vec<u32> = commands.iter().map(|c| c.sequence).collect();
        assert_eq!(sequences, (64..70).collect::<std::vec::Vec<u32>>(), "the rest, in order");
        assert!(commands.iter().all(|c| c.tick == 3), "scheduled for the turn's first tick");
        assert_eq!((host.turn(), host.tick()), (2, 8));
    }

    /// A saved game's host starts at the save's clock: turn 0 grants from tick 5000 and its
    /// commands are scheduled there, the next turn runs on from it, and checksums are compared
    /// by turn as in a fresh game.
    #[test]
    fn a_saved_games_first_turn_starts_at_its_clock() {
        let mut pending = [NONE; 8];
        let mut host = Host::new(2, &mut pending);
        host.start_at(5000);
        assert_eq!((host.turn(), host.tick()), (0, 5000));
        host.submit(mv(1, 0)).unwrap();
        let mut out = [0u8; 512];
        let length = host.send(4, &mut out).unwrap();
        let (turn, commands) = read(&out, length);
        assert_eq!(turn, wire::Turn { turn: 0, first_tick: 5000, ticks: 4 });
        assert_eq!(commands[0].tick, 5000, "scheduled at the save's clock");
        host.checksum(0, 0, 9).unwrap();
        host.checksum(1, 0, 9).unwrap();
        assert_eq!(host.agreed_checksum(0), Some(9), "turn 0 agreed");
        let length = host.send(2, &mut out).unwrap();
        assert_eq!(read(&out, length).0.first_tick, 5004, "on from the first turn");
        assert_eq!((host.turn(), host.tick()), (2, 5006));
    }

    /// A command from a player outside the game or one that has left is refused; one past the
    /// pending storage is dropped as `Full`; a message buffer too small leaves the turn unsent
    /// with its commands still waiting.
    #[test]
    fn a_host_refuses_what_it_cannot_hold() {
        let mut pending = [NONE; 2];
        let mut host = Host::new(2, &mut pending);
        assert_eq!(host.submit(mv(2, 0)), Err(HostError::NoSuchPlayer), "no third player");
        host.submit(mv(0, 0)).unwrap();
        host.submit(mv(1, 1)).unwrap();
        assert_eq!(host.submit(mv(0, 2)), Err(HostError::Full), "storage full");
        assert_eq!(host.send(1, &mut [0u8; 4]), Err(HostError::Small));
        assert_eq!((host.turn(), host.tick()), (0, 0), "not sent");
        let mut out = [0u8; 256];
        let length = host.send(1, &mut out).unwrap();
        assert_eq!(read(&out, length).1.len(), 2, "both commands still waited");
        host.submit(mv(0, 3)).unwrap();
    }

    /// Flow control: with `lead` turns unconfirmed the host may not send; a turn every present
    /// player has answered confirms it and everything before.
    #[test]
    fn the_host_waits_for_confirmations() {
        let mut pending = [NONE; 4];
        let mut host = Host::new(2, &mut pending);
        let mut out = [0u8; 64];
        assert!(host.may_send(0), "nothing is owed at the start");
        host.send(1, &mut out).unwrap();
        assert!(!host.may_send(0), "turn 0 unconfirmed");
        assert!(host.may_send(1));
        host.send(1, &mut out).unwrap();
        assert!(!host.may_send(1), "two unconfirmed");
        assert_eq!(host.lagging(), 0b11, "both owe turn 1");
        host.checksum(0, 1, 5).unwrap();
        assert_eq!(host.lagging(), 0b10, "one answered");
        host.checksum(1, 1, 5).unwrap();
        assert_eq!(host.lagging(), 0);
        assert!(host.may_send(0), "turn 1 confirmed, turn 0 with it");
        assert_eq!(host.agreed_checksum(1), Some(5));
        assert_eq!(host.agreed_checksum(0), None, "turn 0 never answered");
    }

    /// A checksum for a turn not sent, for one before the host's first or for a stale slot is
    /// `BadTurn`; a player not in the game is `NoSuchPlayer`.
    #[test]
    fn a_checksum_must_name_a_sent_turn_and_a_player() {
        let mut pending = [NONE; 4];
        let mut host = Host::new(2, &mut pending);
        let mut out = [0u8; 64];
        assert_eq!(host.checksum(0, 0, 1), Err(HostError::BadTurn), "not sent yet");
        host.send(1, &mut out).unwrap();
        assert_eq!(host.checksum(0, 1, 1), Err(HostError::BadTurn), "still not sent");
        assert_eq!(host.checksum(2, 0, 1), Err(HostError::NoSuchPlayer));
        assert_eq!(host.checksum(0, CHECKSUM_WINDOW, 1), Err(HostError::BadTurn), "a stale slot");
        host.checksum(0, 0, 1).unwrap();
        host.checksum(1, 0, 1).unwrap();
        assert_eq!(host.desync(), None);
    }

    /// Past the vote's first turn, with two players the one that is not the host is out of
    /// sync and resigns in the next turn; before it, a disagreement is reported and nobody
    /// is removed (`notes/network_messages.md` 4.5).
    #[test]
    fn a_vote_removes_the_guest_of_two() {
        let mut pending = [NONE; 4];
        let mut host = Host::new(2, &mut pending);
        host.set_vote_from(1);
        let mut out = [0u8; 64];
        host.send(1, &mut out).unwrap();
        host.send(1, &mut out).unwrap();
        host.checksum(0, 0, 1).unwrap();
        host.checksum(1, 0, 2).unwrap();
        assert_eq!(host.desync(), Some(0), "reported");
        assert_eq!((host.removed(), host.present()), (0, 0b11), "before the vote: nobody goes");
        host.checksum(0, 1, 7).unwrap();
        host.checksum(1, 1, 8).unwrap();
        assert_eq!(host.removed(), 0b10, "the guest is out of sync");
        assert_eq!(host.present(), 0b01);
        let length = host.send(1, &mut out).unwrap();
        let (_, commands) = read(&out, length);
        assert_eq!((commands[0].player, commands[0].action), (1, Action::Resign));
        assert_eq!(host.desync(), Some(0), "the first disagreement stays the desync");
    }

    /// With three players the value most reported wins, and the odd one out resigns; with a
    /// three-way split the host's value wins.
    #[test]
    fn a_vote_of_three_follows_the_majority() {
        let mut pending = [NONE; 4];
        let mut host = Host::new(3, &mut pending);
        host.set_vote_from(0);
        let mut out = [0u8; 64];
        host.send(1, &mut out).unwrap();
        host.checksum(0, 0, 9).unwrap();
        host.checksum(1, 0, 4).unwrap();
        host.checksum(2, 0, 4).unwrap();
        assert_eq!(host.removed(), 0b001, "the host is the odd one out: 4 has two votes");
        let mut pending = [NONE; 4];
        let mut split = Host::new(3, &mut pending);
        split.set_vote_from(0);
        split.send(1, &mut out).unwrap();
        split.checksum(0, 0, 1).unwrap();
        split.checksum(1, 0, 2).unwrap();
        split.checksum(2, 0, 3).unwrap();
        assert_eq!(split.removed(), 0b110, "a three-way tie goes to the host's value");
    }

    /// An empty slot vacated before the game is not awaited and does not resign; after the
    /// first turn nothing can be vacated.
    #[test]
    fn an_empty_slot_is_vacated_before_the_start_only() {
        let mut pending = [NONE; 4];
        let mut host = Host::new(3, &mut pending);
        host.vacate(2).unwrap();
        assert_eq!(host.vacate(2), Err(HostError::NoSuchPlayer), "already empty");
        assert_eq!(host.vacate(3), Err(HostError::NoSuchPlayer), "no such slot");
        assert_eq!(host.present(), 0b011);
        let mut out = [0u8; 64];
        host.send(1, &mut out).unwrap();
        assert_eq!(host.lagging(), 0b011, "the empty slot owes nothing");
        assert_eq!(host.vacate(1), Err(HostError::BadTurn), "the game has begun");
        let length = host.send(1, &mut out).unwrap();
        assert!(read(&out, length).1.is_empty(), "an empty slot resigns nothing");
    }

    /// A host resumed after the old one was lost takes the next turn and tick given, awaits
    /// only the players present, and treats the turn before as answered; `adopt` takes the
    /// one turn the old host sent, if it is the next in line, and refuses any other.
    #[test]
    fn a_resumed_host_continues_from_where_it_was_told() {
        let mut pending = [NONE; 4];
        let mut host = Host::resume((3, 0b101), &mut pending, 50, 120);
        assert_eq!((host.turn(), host.tick(), host.present(), host.lagging()), (50, 120, 0b101, 0));
        assert_eq!(host.checksum(1, 49, 1), Err(HostError::NoSuchPlayer), "player 1 is gone");
        assert_eq!(host.checksum(0, 49, 1), Err(HostError::BadTurn), "before its first turn");
        let late = wire::Turn { turn: 51, first_tick: 120, ticks: 2 };
        assert_eq!(host.adopt(&late), Err(HostError::BadTurn), "not the next turn");
        let wrong = wire::Turn { turn: 50, first_tick: 121, ticks: 2 };
        assert_eq!(host.adopt(&wrong), Err(HostError::BadTurn), "not at its tick");
        let empty = wire::Turn { turn: 50, first_tick: 120, ticks: 0 };
        assert_eq!(host.adopt(&empty), Err(HostError::BadTurn), "no ticks");
        let next = wire::Turn { turn: 50, first_tick: 120, ticks: 4 };
        host.adopt(&next).unwrap();
        assert_eq!((host.turn(), host.tick()), (51, 124));
        let mut out = [0u8; 64];
        let length = host.send(1, &mut out).unwrap();
        assert_eq!(read(&out, length).0, wire::Turn { turn: 51, first_tick: 124, ticks: 1 });
    }
}
