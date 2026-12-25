//! The kick and the removals before the game (`original_kick`), between the port's host of an
//! original game (`original_server`) and the port's own client of one (`original_guest`), in
//! memory: the kicked client is told 5 and leaves, its block reset as `LobbyOnPlayerTypeYes`
//! (005ca733) resets it reaches the others; a client leaving the lobby opens its block, cleared
//! in a random-map game and kept in a scenario (`EEServer::RemovePlayer` 004c2ff7); a client
//! booted while loading is told 6; the host leaving tells everyone 7; and the client's reading
//! of every 0x23 result (`EEClient::HandleMessage` 004b0580).

extern crate std;

use crate::original_engine::{self as engine, Engine};
use crate::original_guest::{self as guest, Guest};
use crate::original_join::{self, Joining};
use crate::original_kick::{self as kick, Answer};
use crate::original_lobby::{self as lobby, GameOptions, PlayerInformation};
use crate::original_server::{
    CLIENT_SLOTS, Config, Heard, Outbox, Phase, Removal, SEND_INTERVAL_MS, Server, To,
};
use crate::original_server_game::slot_bit;
use std::boxed::Box;
use std::vec::Vec;

const VERSION: &[u8] = b"v2.00.3750";
const CONTENT: u32 = 0x140f_4ea6;
const NAMES: [&[u8]; 3] = [b"Host", b"Alice", b"Bob"];

fn options(game_type: u32) -> GameOptions<'static> {
    GameOptions {
        custom_civilizations: 0,
        unapplied: 0,
        cheats: 0,
        difficulty: 1,
        ending_epoch: 14,
        speed: 0,
        game_type,
        variant: 1,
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
    }
}

/// Three people in blocks 0 to 2, in colours 7 to 9 and team 1, the rest closed.
fn config(game_type: u32) -> Config<'static> {
    let blocks: [PlayerInformation<'static>; 16] = core::array::from_fn(|index| {
        let human = index < NAMES.len();
        PlayerInformation {
            index: u32::try_from(index).unwrap(),
            kind: if human { lobby::BLOCK_HUMAN } else { lobby::BLOCK_CLOSED },
            saved_kind: lobby::BLOCK_HUMAN,
            name: if human { NAMES[index] } else { b"" },
            unread: 0,
            colour: u32::try_from(index).unwrap() + 7,
            team: 1,
            citizens: 12,
            ready: 1,
            local: 0,
            last: 1,
        }
    });
    Config {
        options: options(game_type),
        blocks,
        seed: 77,
        host_address: b"10.0.0.1",
        version: VERSION,
        content: CONTENT,
        rate: 20,
        grant: 7,
        interval_ms: SEND_INTERVAL_MS,
        first_number: 5,
    }
}

/// The host and two guests (peers 1 and 2), with what each guest heard.
struct Room {
    server: Box<Server<'static>>,
    guests: Vec<Guest<'static>>,
    to_server: Vec<(u32, Vec<u8>)>,
    to_guests: Vec<(u32, Vec<u8>)>,
    /// Every 0x23 each guest was sent, by peer, and what each one's `dropped` said.
    responses: Vec<(u32, i32, u8)>,
    dropped: Vec<(u32, i32)>,
    heard: Vec<Heard>,
}

impl Room {
    fn new(game_type: u32) -> Room {
        let guests = (1..NAMES.len())
            .map(|at| {
                Guest::new(guest::Config {
                    name: NAMES[at],
                    version: VERSION,
                    content: CONTENT,
                    behind_firewall: false,
                    attempts: 10,
                    neoee: false,
                })
            })
            .collect();
        let mut room = Room {
            server: Box::new(Server::new(config(game_type))),
            guests,
            to_server: Vec::new(),
            to_guests: Vec::new(),
            responses: Vec::new(),
            dropped: Vec::new(),
            heard: Vec::new(),
        };
        room.steps(40);
        assert!(room.server.everyone_joined(), "both joined");
        room
    }

    fn sent(&mut self, out: &Outbox) {
        for (to, bytes) in out.iter() {
            let peers: Vec<u32> = match to {
                To::Peer(peer) => std::vec![peer],
                To::Slots(mask) => (1..=CLIENT_SLOTS)
                    .filter(|s| mask & slot_bit(*s) != 0)
                    .filter_map(|s| self.server.peer(s))
                    .collect(),
            };
            for peer in peers {
                if bytes[1] == engine::CONNECTION_RESPONSE {
                    let Ok((_, Engine::ConnectionResponse { result, slot, .. })) =
                        engine::decode(bytes)
                    else {
                        panic!("a response")
                    };
                    self.responses.push((peer, result, slot));
                }
                self.to_guests.push((peer, bytes.to_vec()));
            }
        }
    }

    fn guest(&self, peer: u32) -> &Guest<'static> {
        &self.guests[usize::try_from(peer - 1).unwrap()]
    }

    fn deliver(&mut self) {
        for (peer, bytes) in core::mem::take(&mut self.to_server) {
            let mut out = Outbox::default();
            let heard = self.server.receive(peer, &bytes, b"10.0.0.9", &mut out).unwrap();
            self.heard.push(heard);
            self.sent(&out);
        }
        for (peer, bytes) in core::mem::take(&mut self.to_guests) {
            let at = usize::try_from(peer - 1).unwrap();
            let mut out = guest::Outbox::default();
            let heard = self.guests[at].receive(&bytes, &mut out).unwrap();
            if let Some(result) = heard.dropped {
                self.dropped.push((peer, result));
            }
            if let Some((_, seed)) = heard.load {
                assert_eq!(seed, 77, "the host's seed");
            }
            self.to_server.extend(out.iter().map(|b| (peer, b.to_vec())));
        }
    }

    fn steps(&mut self, count: u32) {
        for _ in 0..count {
            for _ in 0..16 {
                self.deliver();
            }
            let mut out = Outbox::default();
            let heard = self.server.elapse(50, &mut out);
            self.heard.push(heard);
            self.sent(&out);
            for at in 0..self.guests.len() {
                let mut out = guest::Outbox::default();
                self.guests[at].elapse(50, &mut out);
                let peer = u32::try_from(at + 1).unwrap();
                self.to_server.extend(out.iter().map(|b| (peer, b.to_vec())));
            }
        }
    }

    fn slot_of_name(&self, peer: u32) -> u8 {
        self.server.slot_of(peer).unwrap()
    }
}

/// The host kicks Bob from the setup screen, opening his block: Bob is sent a 0x23 with result
/// 5 and slot 0xff (`RefuseClient`), reads it as "The server has removed you from the game."
/// (0x2717), and is no longer seated; Alice is sent the block reset as the Yes resets it: the
/// type chosen, no name, no team, not ready, five citizens (`dbworld` row 48), the colour kept,
/// and the saved type 3 of the fresh block the message is built from. Bob asking again is
/// refused as no room, his block no longer a person's.
#[test]
fn a_kicked_client_is_told_5_and_the_others_see_its_block_open() {
    let mut room = Room::new(lobby::GAME_RANDOM_MAP);
    let bob = room.slot_of_name(2);
    let mut heard = Heard::default();
    assert_eq!(room.server.kick(2, lobby::BLOCK_OPEN, &mut heard), Some(bob), "Bob's slot");
    assert_eq!(heard.removed.map(|r| r.slot), Some(bob));
    assert_eq!(room.server.slots() & slot_bit(bob), 0, "forgotten at once");
    room.steps(10);
    assert!(room.responses.contains(&(2, kick::REMOVED, lobby::NO_SLOT)), "told 5");
    assert_eq!(room.dropped, [(2, kick::REMOVED)], "Bob alone reads it");
    assert_eq!(
        kick::answer(kick::REMOVED, true),
        Answer::Shown { string: 0x2717, versions: false }
    );
    let block = room.guest(1).block(2).unwrap();
    assert_eq!((block.kind, block.saved_kind, block.name), (lobby::BLOCK_OPEN, 3, &b""[..]));
    assert_eq!((block.team, block.ready, block.citizens, block.colour), (0, 0, 5, 9));
    let mut out = Outbox::default();
    let mut request = [0u8; 128];
    let message = Engine::ConnectionRequest {
        behind_firewall: false,
        version: VERSION,
        player: NAMES[2],
        content: CONTENT,
    };
    let route = engine::Route { for_slot: engine::EVERYONE, from_slot: lobby::NO_SLOT };
    let length = engine::encode(route, &message, &mut request).unwrap() as usize;
    let heard = room.server.receive(9, &request[..length], b"10.0.0.9", &mut out).unwrap();
    assert_eq!(heard.refused, Some((9, original_join::NO_ROOM)), "no block of his name");
}

/// Alice leaves the lobby of a random-map game: her 0x24 says she is exiting, so she alone is
/// sent a 0x23 with 6 (004c2ff7's last flag), and Bob is sent her block opened and cleared to
/// slot 1's colour (`DAT_008a55f0`,
/// 1), no name, team or saved type, five citizens; in a scenario the block opens but keeps its
/// name, colour, team and saved type, the type a saved game seats by.
#[test]
fn a_client_leaving_the_lobby_opens_its_block() {
    for (game_type, cleared) in [(lobby::GAME_RANDOM_MAP, true), (lobby::GAME_SCENARIO, false)] {
        let mut room = Room::new(game_type);
        let alice = room.slot_of_name(1);
        let mut out = guest::Outbox::default();
        room.guests[0].leave(&mut out);
        room.to_server.extend(out.iter().map(|b| (1, b.to_vec())));
        room.steps(10);
        let removed: Vec<Removal> = room.heard.iter().filter_map(|h| h.removed).collect();
        assert_eq!(removed.len(), 1, "removed once");
        assert_eq!(removed[0].slot, alice);
        let farewells: Vec<_> = room.responses.iter().filter(|r| r.1 != 1 && r.1 != 0).collect();
        assert_eq!(farewells.len(), 1, "one farewell: {:?}", room.responses);
        assert_eq!((farewells[0].0, farewells[0].1), (1, kick::BOOTED), "Alice told 6");
        let block = room.guest(2).block(1).unwrap();
        assert_eq!((block.kind, block.ready), (lobby::BLOCK_OPEN, 0), "open, not ready");
        let expected = if cleared {
            (kick::SLOT_COLOURS[1], 0, &b""[..], lobby::BLOCK_OPEN, 5)
        } else {
            (8, 1, NAMES[1], lobby::BLOCK_HUMAN, 12)
        };
        assert_eq!(
            (block.colour, block.team, block.name, block.saved_kind, block.citizens),
            expected
        );
        assert_eq!(room.server.phase(), Phase::Joining, "the lobby goes on");
    }
}

/// While loading, a client booted (as a lagger is, `RemovePlayer(slot, 1, 0)`) is told 5, "The
/// server has removed you from the game." (004c2ff7 sends 6 only for its last flag, a client's
/// own leaving), and its block stays as it was (the loading branch resets nothing); the host
/// leaving before the game tells everyone left 7, "The host of this game has gone away!"
/// (0x271b).
#[test]
fn a_booted_loader_is_told_5_and_a_leaving_host_7() {
    let mut room = Room::new(lobby::GAME_SCENARIO);
    room.server.start_loading();
    let alice = room.slot_of_name(1);
    let mut heard = Heard::default();
    let booted = Removal { slot: alice, out_of_sync: false, exiting: false, booted: true };
    room.server.remove(booted, &mut heard);
    room.steps(4);
    assert_eq!(room.dropped, [(1, kick::REMOVED)], "Alice told 5");
    assert_eq!(
        kick::answer(kick::REMOVED, true),
        Answer::Shown { string: 0x2717, versions: false }
    );
    assert_eq!(room.server.blocks[1].kind, lobby::BLOCK_HUMAN, "loading resets no block");
    let mut heard = Heard::default();
    room.server.dissolve(&mut heard);
    assert_eq!(heard.removed.map(|r| r.slot), Some(engine::FROM_HOST));
    room.steps(4);
    assert_eq!(room.dropped, [(1, kick::REMOVED), (2, kick::HOST_GONE)], "Bob told 7");
    assert_eq!(
        kick::answer(kick::HOST_GONE, true),
        Answer::Shown { string: 0x271b, versions: false }
    );
    assert!(matches!(room.guest(2).joining(), Joining::Joined { .. }), "seated when told");
}

/// The client's reading of each result (004b0580): before admission 1 seats it, 2, 3 and 8
/// show their refusal, 4 the version format; the host's 0x2751 for a started game, and 5 to 7
/// and 9, do nothing there. Seated, 5, 7 and 9 show, 6 is silent, and 0 (the join's completion),
/// 2 and 0x2751 do nothing.
#[test]
fn the_client_reads_each_result_by_whether_it_is_seated() {
    let shown = |string| Answer::Shown { string, versions: false };
    let before = [
        (1, Answer::Admitted),
        (2, shown(0x2711)),
        (3, shown(0x2712)),
        (4, Answer::Shown { string: 0x2718, versions: true }),
        (8, shown(0x76ed)),
        (original_join::ALREADY_STARTED, Answer::Ignored),
        (5, Answer::Ignored),
        (6, Answer::Ignored),
        (7, Answer::Ignored),
        (9, Answer::Ignored),
    ];
    for (result, expected) in before {
        assert_eq!(kick::answer(result, false), expected, "result {result} before admission");
    }
    let after = [
        (0, Answer::Ignored),
        (1, Answer::Ignored),
        (2, Answer::Ignored),
        (5, shown(0x2717)),
        (6, Answer::Silent),
        (7, shown(0x271b)),
        (9, Answer::Shown { string: 0x2751, versions: true }),
        (original_join::ALREADY_STARTED, Answer::Ignored),
    ];
    for (result, expected) in after {
        assert_eq!(kick::answer(result, true), expected, "result {result} when seated");
    }
}

/// While loading, a client that leaves itself (its 0x24 with 1, `RemovePlayer(slot, 0, 1)`) is
/// told 6 and disconnects without a word (004c2ff7's last flag), and one removed with neither
/// flag is told nothing.
#[test]
fn a_loader_that_leaves_is_told_6() {
    let mut room = Room::new(lobby::GAME_SCENARIO);
    room.server.start_loading();
    let (alice, bob) = (room.slot_of_name(1), room.slot_of_name(2));
    let mut heard = Heard::default();
    let left = Removal { slot: alice, out_of_sync: false, exiting: true, booted: false };
    room.server.remove(left, &mut heard);
    let quiet = Removal { slot: bob, out_of_sync: false, exiting: false, booted: false };
    room.server.remove(quiet, &mut heard);
    room.steps(4);
    assert_eq!(room.dropped, [(1, kick::BOOTED)], "Alice told 6, Bob nothing");
    assert_eq!(kick::answer(kick::BOOTED, true), Answer::Silent);
}
