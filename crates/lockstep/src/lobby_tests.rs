//! The lobby (`lobby`) beyond its own tests: which seat a hello gets, what the host's and the
//! client's state machines refuse and in what order, the exact bytes of the messages
//! (`wire` kinds 8 to 12), the setup's hash pinned to FNV-1a's published values, and arbitrary
//! bytes at either side, which must come back as an `Err` and never panic.

extern crate std;

use crate::lobby::{ClientLobby, HostLobby, Lobbied, Lobbying, hash};
use crate::session::{Outbox, SessionError};
use crate::wire::{self, Removal, Welcome};
use std::vec::Vec;

/// What a lobby sent: each message's seat and bytes.
#[derive(Default)]
struct Sent(Vec<(u8, Vec<u8>)>);

impl Outbox for Sent {
    fn send(&mut self, seat: u8, message: &[u8]) {
        self.0.push((seat, message.to_vec()));
    }
}

fn hello_bytes(wanted: u8, rejoin: Option<(u8, u32)>) -> Vec<u8> {
    let mut bytes = [0u8; 16];
    let length = wire::encode_hello(&wire::Hello { wanted, rejoin }, &mut bytes).unwrap();
    bytes[..length as usize].to_vec()
}

fn join(lobby: &mut HostLobby, wanted: u8, token: u32) -> Result<u8, SessionError> {
    lobby.hello(&hello_bytes(wanted, None), token, &mut Sent::default())
}

/// FNV-1a over 64 bits, from its published test vectors: the empty input is the offset basis,
/// and "a" and "foobar" have the values the algorithm's authors list.
#[test]
fn the_setup_hash_is_fnv_1a() {
    assert_eq!(hash(b""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(hash(b"a"), 0xaf63_dc4c_8601_ec8c);
    assert_eq!(hash(b"foobar"), 0x8594_4171_f739_67e8);
    assert_ne!(hash(b"map=1;seed=7"), hash(b"map=1;seed=8"), "one byte changes it");
}

/// A hello gets the seat it wants when that seat is open and free, else the lowest free open
/// one; the host's seat and closed seats are never given; a full lobby, a rejoin and a started
/// game are refused; and the welcome's bytes are the kind, the seat, the seat count and the
/// token.
#[test]
fn seats_go_to_the_wanted_seat_else_the_lowest_free_open_one() {
    let mut lobby = HostLobby::new((6, 1, 0b10_1100), b"setup");
    assert_eq!(join(&mut lobby, 1, 7), Ok(2), "the host's seat is not for clients");
    assert_eq!(join(&mut lobby, 3, 8), Ok(3), "the wanted seat, free and open");
    assert_eq!(join(&mut lobby, 4, 9), Ok(5), "the next open seat after the wanted one is taken");
    assert_eq!(lobby.members(), 0b10_1100);
    assert_eq!(join(&mut lobby, wire::ANY_SLOT, 10), Err(SessionError::Refused), "full");
    assert_eq!(lobby.token(2), 7);
    assert_eq!(lobby.token(0), 0, "a seat nobody holds");
    lobby.dropped(3);
    assert_eq!(join(&mut lobby, 2, 11), Ok(3), "the wanted seat is held, the free one given");
    let mut sent = Sent::default();
    let mut open = HostLobby::new((3, 0, 0b110), b"s");
    assert_eq!(open.hello(&hello_bytes(2, None), 0x0403_0201, &mut sent), Ok(2));
    assert_eq!(sent.0[0], (2, std::vec![wire::KIND_WELCOME, 2, 3, 1, 2, 3, 4]));
    assert_eq!(sent.0[1].1, [wire::KIND_SETUP, 0, 0, 0, 0, 1, 0, b's']);
    open.start(&mut sent);
    assert_eq!(join(&mut open, wire::ANY_SLOT, 5), Err(SessionError::Refused), "started");
    let rejoin = hello_bytes(1, Some((1, 5)));
    let mut fresh = HostLobby::new((3, 0, 0b110), b"s");
    let result = fresh.hello(&rejoin, 6, &mut Sent::default());
    assert_eq!(result, Err(SessionError::Refused), "a rejoin is the session's, not the lobby's");
    fresh.set_open(0);
    assert_eq!(join(&mut fresh, wire::ANY_SLOT, 5), Err(SessionError::Refused), "none open");
    fresh.set_open(0b100);
    assert_eq!(join(&mut fresh, 1, 5), Ok(2), "only seat 2 is open");
}

/// A hello that is not one is an error: empty, a wrong kind, cut short, with a seat number past
/// the lobby's, a rejoin flag over 1, or with bytes after it.
#[test]
fn a_bad_hello_is_an_error() {
    let mut lobby = HostLobby::new((3, 0, 0b110), b"s");
    let mut out = Sent::default();
    let good = hello_bytes(wire::ANY_SLOT, None);
    assert_eq!(lobby.hello(&[], 5, &mut out), Err(SessionError::Wire(wire::Error::Truncated)));
    let mut wrong = good.clone();
    wrong[0] = wire::KIND_WELCOME;
    assert_eq!(lobby.hello(&wrong, 5, &mut out), Err(SessionError::Wire(wire::Error::Kind)));
    for length in 1..good.len() {
        assert!(lobby.hello(&good[..length], 5, &mut out).is_err(), "cut at {length}");
    }
    let mut long = good.clone();
    long.push(0);
    assert!(lobby.hello(&long, 5, &mut out).is_err(), "trailing byte");
    let mut far = good.clone();
    far[1] = 200;
    assert_eq!(lobby.hello(&far, 5, &mut out), Err(SessionError::Wire(wire::Error::Range)));
    let mut flag = good;
    flag[2] = 2;
    assert_eq!(lobby.hello(&flag, 5, &mut out), Err(SessionError::Wire(wire::Error::Range)));
    assert_eq!((lobby.members(), out.0.len()), (0, 0), "nothing happened");
}

/// What the host reads from a seated client: requests with their field, chat, a leave that
/// frees the seat; a message from a seat nobody holds is unexpected, and a kind the lobby does
/// not read, an empty message and a cut or over-long one are errors.
#[test]
fn the_host_reads_requests_chat_and_leaves_and_refuses_the_rest() {
    let mut lobby = HostLobby::new((3, 0, 0b110), b"s");
    join(&mut lobby, 1, 5).unwrap();
    let mut bytes = [0u8; 64];
    let length = wire::encode_request(9, &[1, 2, 3], &mut bytes).unwrap() as usize;
    assert_eq!(bytes[..length], [wire::KIND_REQUEST, 9, 3, 1, 2, 3]);
    assert_eq!(lobby.receive(1, &bytes[..length]), Ok(Lobbied::Request { field: 9 }));
    assert_eq!(lobby.receive(2, &bytes[..length]), Err(SessionError::Unexpected), "a stranger");
    assert_eq!(lobby.receive(1, &[]), Err(SessionError::Wire(wire::Error::Kind)));
    for kind in [0, wire::KIND_TURN, wire::KIND_WELCOME, wire::KIND_SETUP, wire::KIND_START, 99] {
        assert_eq!(
            lobby.receive(1, &[kind, 0, 0, 0, 0]),
            Err(SessionError::Wire(wire::Error::Kind)),
            "kind {kind}"
        );
    }
    assert!(lobby.receive(1, &bytes[..length - 1]).is_err(), "a cut request");
    let mut long = bytes[..length].to_vec();
    long.push(0);
    assert!(lobby.receive(1, &long).is_err(), "a request with a byte after it");
    let too_long = [wire::KIND_REQUEST, 1, 33];
    assert_eq!(
        lobby.receive(1, &too_long),
        Err(SessionError::Wire(wire::Error::Range)),
        "a value over 32 bytes"
    );
    let length = wire::encode_chat(1, b"hi", &mut bytes).unwrap() as usize;
    assert_eq!(bytes[..length], [wire::KIND_CHAT, 1, 2, b'h', b'i']);
    assert_eq!(lobby.receive(1, &bytes[..length]), Ok(Lobbied::Chat));
    assert!(lobby.receive(1, &[wire::KIND_LEAVE, 0]).is_err(), "a leave has no body");
    assert_eq!(lobby.members(), 0b10, "still seated after the bad leave");
    assert_eq!(lobby.receive(1, &[wire::KIND_LEAVE]), Ok(Lobbied::Left));
    assert_eq!((lobby.members(), lobby.token(1)), (0, 0));
}

/// A chat line goes to every other seated client and nobody else, and is refused over 160
/// bytes; a revision goes to every client and the revision counts up; removing a seat nobody
/// holds sends nothing, and the removal notice is three bytes.
#[test]
fn chat_and_setups_reach_the_right_seats() {
    let mut lobby = HostLobby::new((4, 0, 0b1110), b"v0");
    for (wanted, token) in [(1, 5), (2, 6)] {
        join(&mut lobby, wanted, token).unwrap();
    }
    let mut out = Sent::default();
    lobby.chat(1, b"hello", &mut out).unwrap();
    assert_eq!(out.0, [(2, std::vec![wire::KIND_CHAT, 1, 5, b'h', b'e', b'l', b'l', b'o'])]);
    let mut out = Sent::default();
    lobby.chat(0, b"host", &mut out).unwrap();
    let to: Vec<u8> = out.0.iter().map(|(seat, _)| *seat).collect();
    assert_eq!(to, [1, 2], "the host's line goes to every client");
    let line = [b'x'; 161];
    assert_eq!(lobby.chat(1, &line, &mut Sent::default()), Err(SessionError::Unexpected));
    assert!(lobby.chat(1, &line[..160], &mut Sent::default()).is_ok(), "160 is the limit");
    let mut out = Sent::default();
    lobby.set_setup(b"v1", &mut out);
    assert_eq!(lobby.revision(), 1);
    assert_eq!(out.0.len(), 2, "both clients");
    assert_eq!(out.0[0].1, [wire::KIND_SETUP, 1, 0, 0, 0, 2, 0, b'v', b'1']);
    let mut out = Sent::default();
    lobby.remove(3, &mut out);
    assert!(out.0.is_empty(), "a seat nobody holds is not told");
    lobby.remove(2, &mut out);
    assert_eq!(out.0, [(2, std::vec![wire::KIND_REMOVED, 2, Removal::Left as u8])]);
    assert_eq!(lobby.members(), 0b10);
    let mut out = Sent::default();
    lobby.set_setup(&[0u8; 512], &mut out);
    assert_eq!(out.0.len(), 1, "one client left, the largest setup the wire carries");
}

/// A client's order of events: a setup, a start or a removal-free message before the welcome
/// is unexpected where the original's lobby would not have it, a second welcome too; a start
/// must name the revision and hash it holds, and a setup after the start is refused.
#[test]
fn a_client_follows_welcome_setup_start_in_order() {
    let mut client = ClientLobby::new(2);
    let mut bytes = [0u8; 600];
    let setup = wire::encode_setup(3, b"abc", &mut bytes).unwrap() as usize;
    let setup = bytes[..setup].to_vec();
    assert_eq!(client.receive(&setup), Err(SessionError::Unexpected), "before the welcome");
    let welcome = Welcome { player: 2, players: 3, token: 9 };
    let length = wire::encode_welcome(&welcome, &mut bytes).unwrap() as usize;
    let welcome_bytes = bytes[..length].to_vec();
    assert_eq!(client.receive(&welcome_bytes), Ok(Lobbying::Welcome(welcome)));
    assert_eq!(client.receive(&welcome_bytes), Err(SessionError::Unexpected), "twice");
    assert_eq!(client.revision(), None);
    let length = wire::encode_start(3, hash(b"abc"), &mut bytes).unwrap() as usize;
    let start = bytes[..length].to_vec();
    assert_eq!(client.receive(&start), Err(SessionError::Unexpected), "no setup held yet");
    assert_eq!(client.receive(&setup), Ok(Lobbying::Setup { revision: 3 }));
    assert_eq!((client.revision(), client.setup()), (Some(3), &b"abc"[..]));
    let length = wire::encode_start(4, hash(b"abc"), &mut bytes).unwrap() as usize;
    assert_eq!(client.receive(&bytes[..length]), Err(SessionError::Unexpected), "revision");
    let length = wire::encode_start(3, hash(b"abd"), &mut bytes).unwrap() as usize;
    assert_eq!(client.receive(&bytes[..length]), Err(SessionError::Unexpected), "hash");
    assert!(!client.started());
    assert_eq!(client.receive(&start), Ok(Lobbying::Start));
    assert!(client.started());
    assert_eq!(client.receive(&setup), Err(SessionError::Unexpected), "fixed once started");
    let length = wire::encode_removed(2, Removal::Left, &mut bytes).unwrap() as usize;
    let removed = client.receive(&bytes[..length]);
    assert_eq!(removed, Ok(Lobbying::Removed { player: 2, reason: Removal::Left }));
}

/// A client's own messages: a hello wanting its seat, requests and chat that are too long are
/// `None`, and the chat carries its seat once welcomed (0 before).
#[test]
fn a_clients_messages_are_bounded() {
    let client = ClientLobby::new(2);
    let mut out = [0u8; 600];
    let length = client.hello(&mut out) as usize;
    assert_eq!(out[..length], [wire::KIND_HELLO, 2, 0, 0, 0, 0, 0, 0]);
    assert_eq!(client.request(1, &[0; 33], &mut out), None);
    assert_eq!(client.request(1, &[0; 32], &mut out), Some(35));
    assert_eq!(client.chat(&[b'x'; 161], &mut out), None);
    assert_eq!(client.chat(b"hi", &mut out), Some(5));
    assert_eq!(out[1], 0, "no seat before the welcome");
    assert_eq!(client.request(1, &[1], &mut [0u8; 2]), None, "a buffer too small");
}

/// Arbitrary bytes at either end, in every state, are errors or accepted messages, never a
/// panic: every first byte with random bodies of several lengths, at a host with clients and at
/// a client before the welcome, after it and after the start.
#[test]
fn arbitrary_bytes_never_panic() {
    let mut state = 0x0bad_cafeu32;
    let mut next = move || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        u8::try_from((state >> 16) & 0xff).unwrap()
    };
    for kind in 0..=255u8 {
        for length in [0usize, 1, 2, 3, 4, 7, 8, 13, 16, 64, 520, 600] {
            for _ in 0..6 {
                let mut bytes: Vec<u8> = (0..length).map(|_| next()).collect();
                if length > 0 {
                    bytes[0] = kind;
                }
                let mut host = HostLobby::new((4, 0, 0b1110), b"setup");
                let _ = host.hello(&bytes, 5, &mut Sent::default());
                join(&mut host, 1, 6).unwrap();
                let _ = host.receive(1, &bytes);
                let _ = host.receive(3, &bytes);
                let mut client = ClientLobby::new(wire::ANY_SLOT);
                let _ = client.receive(&bytes);
                let welcome = Welcome { player: 1, players: 4, token: 6 };
                let mut buffer = [0u8; 16];
                let length = wire::encode_welcome(&welcome, &mut buffer).unwrap() as usize;
                let _ = client.receive(&buffer[..length]);
                let _ = client.receive(&bytes);
                let length = wire::encode_setup(0, b"setup", &mut [0u8; 32]).unwrap();
                assert_eq!(length, 12);
                let _ = client.receive(&bytes);
                let _ = (client.setup(), client.revision(), client.started(), client.welcome());
            }
        }
    }
}

/// The host kicks the client in seat 2: that client is sent a removal for its own seat saying
/// it was kicked, the other client is told seat 2 went the same way, and the seat is free for
/// the next hello. Its bytes are the kind, the seat and reason 5.
#[test]
fn a_kicked_client_is_told_and_its_seat_freed() {
    let mut lobby = HostLobby::new((4, 0, 0b0110), b"setup");
    assert_eq!(join(&mut lobby, 1, 7), Ok(1));
    assert_eq!(join(&mut lobby, 2, 8), Ok(2));
    let mut sent = Sent::default();
    lobby.kick(2, &mut sent);
    let removal = std::vec![wire::KIND_REMOVED, 2, 5];
    assert_eq!(sent.0, [(2, removal.clone()), (1, removal)], "the kicked one, then the rest");
    assert_eq!(lobby.members(), 0b0010, "seat 2 free");
    let mut client = ClientLobby::new(wire::ANY_SLOT);
    let welcome = Welcome { player: 2, players: 4, token: 8 };
    let mut bytes = [0u8; 16];
    let length = wire::encode_welcome(&welcome, &mut bytes).unwrap() as usize;
    client.receive(&bytes[..length]).unwrap();
    let told = client.receive(&sent.0[0].1).unwrap();
    assert_eq!(told, Lobbying::Removed { player: 2, reason: Removal::Kicked });
    assert_eq!(join(&mut lobby, wire::ANY_SLOT, 9), Ok(2), "the next comer takes it");
}

/// A refused hello is answered with the original's join result: no room while the lobby is
/// full, the game in progress once it started (0x2751). The answer is the kind and the result
/// as a little-endian `i32`; a client not yet welcomed reads it, a welcomed one refuses it, and
/// a refusal saying "accepted" is out of range.
#[test]
fn a_refused_hello_says_why_as_the_original_does() {
    use crate::original_join::{ACCEPTED, ALREADY_STARTED, NO_ROOM};
    let mut lobby = HostLobby::new((2, 0, 0b10), b"setup");
    assert_eq!(join(&mut lobby, 1, 7), Ok(1));
    assert_eq!(join(&mut lobby, 1, 8), Err(SessionError::Refused));
    assert_eq!(lobby.refusal(), NO_ROOM, "full");
    lobby.dropped(1);
    lobby.start(&mut Sent::default());
    assert_eq!(join(&mut lobby, 1, 9), Err(SessionError::Refused));
    assert_eq!(lobby.refusal(), ALREADY_STARTED, "in progress");
    let mut bytes = [0u8; 8];
    let length = wire::encode_refused(ALREADY_STARTED, &mut bytes).unwrap() as usize;
    assert_eq!(bytes[..length], [wire::KIND_REFUSED, 0x51, 0x27, 0, 0]);
    let mut client = ClientLobby::new(wire::ANY_SLOT);
    let told = client.receive(&bytes[..length]).unwrap();
    assert_eq!(told, Lobbying::Refused { result: ALREADY_STARTED });
    let welcome = Welcome { player: 1, players: 2, token: 7 };
    let mut welcomed = [0u8; 16];
    let welcome_length = wire::encode_welcome(&welcome, &mut welcomed).unwrap() as usize;
    client.receive(&welcomed[..welcome_length]).unwrap();
    assert_eq!(client.receive(&bytes[..length]), Err(SessionError::Unexpected), "seated");
    let accepted = [wire::KIND_REFUSED, 1, 0, 0, 0];
    assert_eq!(wire::decode_refused(&accepted), Err(wire::Error::Range));
    assert_eq!(wire::decode_refused(&bytes[..4]), Err(wire::Error::Truncated));
    assert_ne!(ACCEPTED, NO_ROOM);
}
