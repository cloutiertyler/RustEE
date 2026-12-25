//! Malformed room messages: a body from a peer (0x64 to 0x6a, 00679cb2) or a join reply
//! (00679a65) that is cut short, padded, or holds values past a limit must come back as `Err`
//! or change nothing it should not, never a panic. After every body, the room must still
//! write its own state and answer the questions the lobby screen asks of it. Seeded: a
//! failure replays from its seed.

use super::*;
use crate::fuzz::{Rng, mutate};

/// A hosted room that plays a scenario file.
fn with_file() -> Room {
    let mut room = hosted();
    let name: Vec<u8> = "probe.scn".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let file = GameFile::new(&name, 4096, 0xabcd, FILE_TRANSFER_PORT).unwrap();
    room.choose_file(true, file, &mut Record::default());
    room
}

/// Every body the room sends for its own state, and the fields of a join reply.
fn corpus() -> Vec<Vec<u8>> {
    let mut bodies = Vec::new();
    for room in [hosted(), with_file()] {
        let mut sink = Record::default();
        for option in 0..OPTIONS {
            room.send_option(option, &mut sink);
        }
        room.send_game_state(&mut sink);
        room.broadcast_connect_status(1, true, true, &mut sink);
        Room::new(false, 20).send_connect_status(true, &mut sink);
        room.send_cancel_connect(&mut sink);
        room.change_player_option(1, TEAM, 3, &mut sink);
        bodies.extend(sink.sent.into_iter().map(|(_, body)| body));
        let mut state = [0u8; 700];
        let length = room.write_state(false, &mut state).unwrap();
        bodies.push(state[..crate::index(length)].to_vec());
    }
    for kind in [PLAYER_OPTION, PLAYER_OPTION_REQUEST, CONNECT_STATUS, CONNECT_STATUS_TO_HOST] {
        bodies.push(std::vec![kind, 1, TEAM, 2]);
    }
    assert!(bodies.len() > 30, "options, states and requests: {}", bodies.len());
    bodies
}

/// What a room must still do after any body: write its state, name its problems, and keep
/// every slot's state a state the screens know how to draw.
fn still_sound(room: &mut Room) {
    let mut state = [0u8; 700];
    room.write_state(true, &mut state).expect("the state still fits");
    let _ = room.start_problem();
    room.count_players(false, &mut Record::default());
    room.make_colours_distinct();
    for slot in 0..room.rows() {
        let _ = room.absent_name(slot);
        let _ = room.slot(slot).map(|s| (s.plays(), s.holds_colour()));
    }
    let _ = room.taken_colours(0);
    assert!(room.slot(room.rows()).is_none(), "its rows and no more");
}

/// Every type byte with random bodies, to a host, a joiner, and a joiner given a reply.
#[test]
fn random_bodies_never_panic() {
    for seed in 0..60 {
        let mut rng = Rng::new(seed);
        for kind in 0..=255u8 {
            let mut body = rng.bytes(120);
            if body.is_empty() {
                body.push(kind);
            }
            body[0] = kind;
            for mut room in [hosted(), Room::new(false, 20), with_file()] {
                let from = (u16::from(rng.byte() % 5), rng.byte() % 10);
                let _ = room.receive(from, &body, NOBODY, &mut Record::default());
                still_sound(&mut room);
            }
        }
    }
}

/// The room's own messages with a few bytes wrong, cut or added, in sequence, to a host and
/// a joiner.
#[test]
fn mutated_room_messages_never_panic() {
    let bodies = corpus();
    let everyone: Context<'_> = Context { seated: &|_| true, dialog: true };
    for seed in 0..1000 {
        let mut rng = Rng::new(500 + seed);
        let mut host = hosted();
        let mut guest = Room::new(false, 20);
        for _ in 0..40 {
            let body = &bodies[rng.below(u32::try_from(bodies.len()).unwrap()) as usize];
            let body = mutate(&mut rng, body);
            let from = (u16::from(rng.byte() % 4), rng.byte() % 9);
            let ctx = if rng.below(2) == 0 { NOBODY } else { everyone };
            let _ = host.receive(from, &body, ctx, &mut Record::default());
            let _ = guest.receive(from, &body, ctx, &mut Record::default());
        }
        still_sound(&mut host);
        still_sound(&mut guest);
    }
}

/// Every prefix of a real join reply is refused and leaves the joiner's room as it was; the
/// whole reply is accepted, and so is one with bytes past its fields, which are not read.
#[test]
fn a_cut_join_reply_changes_nothing() {
    for host in [hosted(), with_file()] {
        let mut reply = [0u8; 700];
        let length = crate::index(host.write_state(false, &mut reply).unwrap());
        let members = [(1u16, 0u8), (2, 1)];
        let mut guest = Room::new(false, 20);
        let before = guest.clone();
        for cut in 0..length {
            let result = guest.accept_reply(&reply[..cut], &members, 2);
            assert!(result.is_err(), "a reply cut at {cut} of {length}");
            assert_eq!(guest.option(UNIT_LIMIT), before.option(UNIT_LIMIT), "unchanged");
            assert_eq!(guest.own(), before.own(), "no seat taken");
        }
        let mut padded = reply[..length].to_vec();
        padded.push(0);
        let mut longer = guest.clone();
        assert_eq!(guest.own(), None, "a refused reply seats nobody");
        assert!(guest.accept_reply(&reply[..length], &members, 2).is_ok());
        assert_eq!(guest.own(), Some(2));
        assert!(longer.accept_reply(&padded, &members, 2).is_ok());
        assert_eq!(longer.own(), Some(2));
        assert_eq!(longer.option(UNIT_LIMIT), guest.option(UNIT_LIMIT), "the same room");
    }
}

/// A join reply with a few bytes wrong never panics, and the room it leaves is sound
/// whether it took the reply or refused it; members and seats past the room's are ignored.
#[test]
fn mutated_join_replies_never_panic() {
    let bodies = corpus();
    for seed in 0..1500 {
        let mut rng = Rng::new(900 + seed);
        let base = &bodies[rng.below(u32::try_from(bodies.len()).unwrap()) as usize];
        let reply = mutate(&mut rng, base);
        let members = [
            (u16::from(rng.byte()), rng.byte()),
            (u16::from(rng.byte()), rng.byte() % 10),
            (0, rng.byte()),
        ];
        let mut room = Room::new(false, 20);
        let own = rng.byte();
        let _ = room.accept_reply(&reply, &members, own);
        still_sound(&mut room);
    }
}

/// The download percent never reaches 100 before the whole file is here, for any sizes.
#[test]
fn transfer_progress_is_bounded_for_any_sizes() {
    let mut rng = Rng::new(77);
    let mut room = Room::new(false, 20);
    for _ in 0..500 {
        let word = |rng: &mut Rng| u32::try_from(rng.next() >> 32).unwrap();
        let (received, total) = (word(&mut rng), word(&mut rng));
        let percent = room.transfer_progress(received, total);
        assert!(percent <= 100);
        assert_eq!(percent == 100, received == total, "100 only when whole");
    }
    for edge in [0, 1, u32::MAX] {
        assert!(room.transfer_progress(edge, 0) <= 100, "a zero total divides nothing");
    }
}

/// The percent is the original's double arithmetic truncated (00678f88: `fild`, `fidiv`,
/// `fmul` by 100.0, `_ftol`): 29 of 100 is 0.29 × 100 = 28.999999999999996, so 28, where the
/// exact quotient would give 29; 1 of 3 is 33; half is 50.
#[test]
fn transfer_progress_rounds_as_the_double_quotient() {
    let mut room = Room::new(false, 20);
    assert_eq!(room.transfer_progress(29, 100), 28);
    assert_eq!(room.transfer_progress(1, 3), 33);
    assert_eq!(room.transfer_progress(50, 100), 50);
    assert_eq!(room.transfer_progress(7, 7), 100);
}
