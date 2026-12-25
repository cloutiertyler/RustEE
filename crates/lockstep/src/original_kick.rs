//! Removing a person from the original's game before it starts, and what the removed client
//! is told (`notes/neoee_host.md` 14).
//!
//! **The kick.** On the multiplayer setup screen the host changes a person's slot to another
//! type (`EEUIELEChangePlayerType::ProcessEvent` 005ca51d), confirms "Boot this Player"
//! ([`CONFIRM_STRING`], `ShowErrorFormQuestion_0065c6e5`), and the Yes
//! (`LobbyOnPlayerTypeYes` 005ca733) resets the block under the new type: no name, no team,
//! not ready, the default citizen bonus ([`CITIZENS_RESET`]), the colour kept. Then
//! `EEServer::RefuseClient` (004c3407) sends the block's client a 0x23 with result
//! [`REMOVED`] (its slot 0xff), forgets the slot, and sends everyone the block (0x5b,
//! `FUN_004c4be4`) **[sure]**.
//!
//! **Any removal before the game** (`EEServer::RemovePlayer` 004c2ff7, while the server's
//! state `+0x174` is 0 in the lobby, or 1 or 2 while loading): the removed client is sent a 0x23
//! with [`BOOTED`] when it left itself, else [`REMOVED`] when booted, else nothing; in the lobby
//! its block opens again (kind 3, its transfer aborted, not ready), and in a random-map game
//! (`DAT_00918bf4` 0) also loses its name, team and saved type, takes its slot's colour
//! ([`SLOT_COLOURS`]) and the default citizen bonus, and everyone is sent it (0x5b). The host
//! removing itself (slot 0xfe) sends every client a 0x23 with [`HOST_GONE`]. In a game the
//! removal is the 0x2b of `original_server_game` instead.
//!
//! **The client** (`EEClient::HandleMessage` 004b0580) reads a 0x23 by whether it was admitted
//! (`+0xe1`): before, results 2, 3, 4 and 8 show their refusal and disconnect; after, 5 and 7
//! show their message, 6 disconnects silently and 9 shows "The Game Is In Progress"
//! ([`answer`]).

use crate::original_engine::{self as engine, EVERYONE, Engine, FROM_HOST, Route};
use crate::original_lobby::{self as lobby, BLOCK_OPEN, BLOCKS, Lobby};
use crate::original_server::{
    Client, DATAGRAM_BYTES_MAX, Heard, Outbox, Phase, Removal, Server, To,
};

/// A 0x23's results that end a client's stay (`EEServer::RemovePlayer` 004c2ff7,
/// `RefuseClient` 004c3407): removed by the host or out of sync, booted, and the host gone.
pub const REMOVED: i32 = 5;
pub const BOOTED: i32 = 6;
pub const HOST_GONE: i32 = 7;
/// The result whose message is "The Game Is In Progress" on an admitted client
/// (`HandleMessage`'s case 9). No host code sends it: a host refuses a started game with
/// 0x2751 (`original_join::ALREADY_STARTED`), which no branch of the client reads.
pub const IN_PROGRESS: i32 = 9;
/// "Boot this Player", the question before a kick (005ca51d).
pub const CONFIRM_STRING: u32 = 0x2716;
/// The citizen bonus a reset block takes: `dbworld` row 48's integer (`GetRecord28_0059e3c5(
/// .., 0x30)+0x10` in 004c2ff7 and 005ca733), 5 in the shipped data (checked against the
/// user's `dbworld` by the app's test `the_kick_resets_citizens_as_dbworld_says`).
pub const CITIZENS_RESET: u32 = 5;
/// The colour each block takes when a random-map game's block opens again (`DAT_008a55f0`,
/// sixteen words of the binary's data, read from the user's `Empire Earth.exe`) **[sure]**.
pub const SLOT_COLOURS: [u32; BLOCKS as usize] =
    [0, 1, 4, 9, 2, 15, 5, 6, 8, 9, 10, 11, 12, 13, 14, 15];

const _: () = assert!(REMOVED == 5 && BOOTED == 6 && HOST_GONE == 7);
const _: () = assert!(SLOT_COLOURS[0] == 0 && SLOT_COLOURS[15] == 15);

/// A 0x23 owed to a removed client: its peer, the slot it names and the result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Farewell {
    pub peer: u32,
    pub slot: u8,
    pub result: i32,
}

/// What an original client does with a 0x23 (`EEClient::HandleMessage` 004b0580).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Result 1 before admission: seated.
    Admitted,
    /// Shows the language DLL's string `string` and disconnects; `versions` when the string
    /// is a format given the host's version and its own (`sprintf` with the response's version
    /// and `DAT_00913264`).
    Shown { string: u32, versions: bool },
    /// Disconnects saying nothing (result 6, booted).
    Silent,
    /// Nothing at all: no message, no disconnection (the join's completion, result 0, and any
    /// result the branches do not name, the host's 0x2751 among them).
    Ignored,
}

/// The client's reading of a 0x23 with `result`, `admitted` or not yet. In a WON game a refusal
/// before admission goes to the connecting dialog instead (`FUN_0067f2a5(1)`,
/// `PostUserEvent_0067c6a0(0)`), which `original_won_join` shows.
pub fn answer(result: i32, admitted: bool) -> Answer {
    let shown = |string| Answer::Shown { string, versions: false };
    let answer = match (admitted, result) {
        (false, crate::original_join::ACCEPTED) => Answer::Admitted,
        (false, crate::original_join::NAME_TAKEN) => shown(0x2711),
        (false, crate::original_join::DIFFERENT_DATA) => shown(0x76ed),
        (false, crate::original_join::NO_ROOM) => shown(0x2712),
        (false, crate::original_join::WRONG_VERSION) => {
            Answer::Shown { string: 0x2718, versions: true }
        }
        (true, REMOVED) => shown(0x2717),
        (true, HOST_GONE) => shown(0x271b),
        (true, IN_PROGRESS) => Answer::Shown { string: 0x2751, versions: true },
        (true, BOOTED) => Answer::Silent,
        _ => Answer::Ignored,
    };
    assert!(admitted || answer != Answer::Silent, "only a seated client is booted");
    assert!(!admitted || answer != Answer::Admitted, "admitted once");
    answer
}

/// The kick and the removals before the game.
impl<'a> Server<'a> {
    /// The host kicks the person in block `block`, giving the block the type `kind` its combo
    /// chose (`LobbyOnPlayerTypeYes` 005ca733, `RefuseClient` 004c3407): the block is reset
    /// and sent to everyone, and its client, if any, is told [`REMOVED`] and leaves. Only
    /// before loading starts. Returns the client's slot.
    pub fn kick(&mut self, block: u8, kind: u32, heard: &mut Heard) -> Option<u8> {
        assert!((1..BLOCKS).contains(&block), "a block other than the host's");
        assert_eq!(self.phase, Phase::Joining, "on the setup screen");
        let at = usize::from(block);
        let mut reset = self.blocks[at];
        (reset.kind, reset.ready, reset.citizens) = (kind, 0, CITIZENS_RESET);
        (reset.name, reset.unread, reset.team) = (&[], 0, 0);
        self.blocks[at] = reset;
        let slot = (1..=crate::original_server::CLIENT_SLOTS)
            .find(|s| self.clients[usize::from(*s)].is_some_and(|c| c.block == block));
        if let Some(slot) = slot {
            let client = self.clients[usize::from(slot)].take().expect("found");
            let farewell = Farewell { peer: client.peer, slot: lobby::NO_SLOT, result: REMOVED };
            self.farewells[usize::from(slot)] = Some(farewell);
            heard.removed =
                Some(Removal { slot, out_of_sync: false, exiting: false, booted: false });
        }
        // `FUN_004c4be4` builds the message from a fresh block and copies every field but the
        // saved type and the local flag, which keep the fresh block's 3 and 0.
        self.send_block(block, BLOCK_OPEN);
        assert!(slot.is_none_or(|s| self.clients[usize::from(s)].is_none()), "gone");
        assert_eq!(self.blocks[at].kind, kind, "the type chosen");
        slot
    }

    /// The host leaves before the game (`RemovePlayer(0xfe, ..)`): every client is told
    /// [`HOST_GONE`] and forgotten. The caller closes the game.
    pub fn dissolve(&mut self, heard: &mut Heard) {
        assert!(self.phase <= Phase::MainScreen, "before the game");
        let removal =
            Removal { slot: FROM_HOST, out_of_sync: false, exiting: false, booted: false };
        self.remove(removal, heard);
        assert_eq!(self.slots(), 0, "nobody left");
    }

    /// `RemovePlayer`'s lobby and loading branch for a client already taken from its slot.
    ///
    /// `EEServer::RemovePlayer(slot, a, b)` (004c2ff7) hands a game's removal on as
    /// `RemovePlayerFromGameInProgress(slot, a, 0, b)` (lle:1005499e), whose 0x2b carries its
    /// second argument as booted (`+0xf`) and its fourth as exiting (`+0xe`): a lagger is
    /// removed with `(slot, 1, 0)` (`BootAllLaggers` lle:10053ea0) and a client's 0x24 with
    /// `(slot, 0, its byte)` (004c3839, the action 008297c0, 00404da1). Before the game the
    /// same two flags choose the 0x23: `b` (exiting) result 6, else `a` (booted) result 5, else
    /// none. So a client that leaves while the others load is told 6 and disconnects without a
    /// word, and a lagger booted then is told 5, "The server has removed you from the game."
    pub(crate) fn before_game_removal(&mut self, removal: Removal, client: &Client) {
        if self.phase > Phase::MainScreen {
            return;
        }
        let result = if removal.exiting {
            Some(BOOTED)
        } else if removal.booted {
            Some(REMOVED)
        } else {
            None
        };
        if let Some(result) = result {
            let farewell = Farewell { peer: client.peer, slot: removal.slot, result };
            self.farewells[usize::from(removal.slot)] = Some(farewell);
        }
        if self.phase == Phase::Joining {
            self.open_block(client.block);
        }
        assert!(removal.slot != FROM_HOST, "a client's removal");
    }

    /// `RemovePlayer(0xfe, ..)` before the game: a 0x23 with [`HOST_GONE`] to every client,
    /// each slot forgotten.
    pub(crate) fn before_game_host_removal(&mut self, removal: Removal) {
        if self.phase > Phase::MainScreen {
            return;
        }
        for slot in 1..=crate::original_server::CLIENT_SLOTS {
            if let Some(client) = self.clients[usize::from(slot)].take() {
                let farewell = Farewell { peer: client.peer, slot, result: HOST_GONE };
                self.farewells[usize::from(slot)] = Some(farewell);
            }
        }
        assert_eq!(removal.slot, FROM_HOST, "the host's own");
        assert_eq!(self.slots(), 0, "every client told");
    }

    /// A block left in the lobby opens again (004c2ff7, state 0): not ready, not local, its
    /// transfer gone (the caller's), and in a random-map game also cleared to its slot's colour
    /// and the defaults; then it goes to everyone.
    fn open_block(&mut self, block: u8) {
        let at = usize::from(block);
        let mut open = self.blocks[at];
        (open.kind, open.ready, open.local) = (BLOCK_OPEN, 0, 0);
        if self.config.options.game_type == lobby::GAME_RANDOM_MAP {
            (open.saved_kind, open.name, open.unread, open.team) = (BLOCK_OPEN, &[], 0, 0);
            (open.colour, open.citizens, open.last) = (SLOT_COLOURS[at], CITIZENS_RESET, 0);
        }
        self.blocks[at] = open;
        self.send_block(block, open.saved_kind);
        assert_eq!(self.blocks[at].kind, BLOCK_OPEN, "open");
        assert!(!self.human_block(block), "no longer a person's");
    }

    /// Queues block `block` for everyone (0x5b from the host), with `saved_kind`.
    fn send_block(&mut self, block: u8, saved_kind: u32) {
        let mut message = self.blocks[usize::from(block)];
        (message.index, message.local, message.saved_kind) = (u32::from(block), 0, saved_kind);
        let route = Route { for_slot: EVERYONE, from_slot: FROM_HOST };
        self.enqueue_lobby(route, &Lobby::PlayerInformation(message));
        assert!(block < BLOCKS, "one of sixteen");
        assert!(self.queued > 0, "queued");
    }

    /// The owed 0x23s, each to its peer as a datagram (`SendMessageTo`), the host's version in
    /// it as every response the host writes carries (`DAT_00913260`).
    pub(crate) fn send_farewells(&mut self, out: &mut Outbox) {
        for at in 0..self.farewells.len() {
            let Some(farewell) = self.farewells[at].take() else { continue };
            let response = Engine::ConnectionResponse {
                result: farewell.result,
                unread: 0,
                slot: farewell.slot,
                tick: self.next_number,
                version: self.config.version,
            };
            let route = Route { for_slot: EVERYONE, from_slot: FROM_HOST };
            let mut bytes = [0u8; DATAGRAM_BYTES_MAX as usize];
            let length = engine::encode(route, &response, &mut bytes).expect("a short response");
            out.push(To::Peer(farewell.peer), &bytes[..crate::index(length)]);
        }
        assert!(self.farewells.iter().all(Option::is_none), "every one sent");
        assert!(out.count <= crate::original_server::OUTBOX_DATAGRAMS, "within the outbox");
    }
}
