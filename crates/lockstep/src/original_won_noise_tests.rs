//! Whole WON lobbies under noise: a host's room and its joiners' rooms talk, and some of their
//! frames arrive damaged, twice, or as bytes nobody sent, as any machine on the network can
//! send them. Whatever arrives is taken or refused: an assertion that trips here would end the
//! host's game for everyone. A seed makes one lobby's whole evening, the same every time.

extern crate std;
use crate::fuzz::{Rng, mutate};
use crate::original_room::{self as room, GameFile};
use crate::original_won::{self, LanHost, Outbox, next_frame};
use crate::original_won_join::{Claim, LanGuest, NEOEE_CONTENT, Phase, UNPINGED};
use std::vec::Vec;

const GENERATORS: u32 = 5;
const HOME: [u8; 4] = [10, 0, 0, 1];
const GUESTS: usize = 4;

/// Frames by connection, as either side sends them.
#[derive(Default)]
struct Wire(Vec<(u32, Vec<u8>)>);

impl Outbox for Wire {
    fn send(&mut self, connection: u32, frame: &[u8]) {
        self.0.push((connection, frame.to_vec()));
    }
}

/// `frame` as a bad peer may send it: its body mutated, or its type another.
fn damage(draws: &mut Rng, frame: &[u8]) -> (u8, Vec<u8>) {
    let read = next_frame(frame).unwrap().unwrap();
    let kind = if draws.below(8) == 0 { draws.edge_byte() } else { read.kind };
    (kind, mutate(draws, read.body))
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn joiner(name: &[u8]) -> LanGuest<'_> {
    let claim = Claim {
        name,
        password: &[],
        version: &[],
        number: NEOEE_CONTENT,
        ping: UNPINGED,
        hello: None,
    };
    LanGuest::new(claim, GENERATORS)
}

/// What a screen reads of a room each frame.
fn looked_at(room: &room::Room, name: &[u8]) {
    for option in 0..room::OPTIONS {
        let _ = room.option(option);
    }
    for index in 0..room::SLOTS {
        let slot = room.slot(index).unwrap();
        let _ = (slot.plays(), slot.holds_colour(), room.absent_name(index));
        let _ = room.player_block(index, name);
        let _ = room.free_colour(index, 3);
    }
    let _ = (room.start_problem(), room.file(), room.may_be_ready(), room.own());
}

/// One thing the host does at its screen.
fn host_acts(host: &mut LanHost, draws: &mut Rng, out: &mut Wire) {
    match draws.below(7) {
        0 => {
            let option = u8::try_from(draws.below(u32::from(room::OPTIONS))).unwrap();
            let value = draws.below(room::limit(option, GENERATORS));
            let _ = host.set_option(option, value, out);
        }
        1 | 2 => {
            let index = u8::try_from(draws.below(u32::from(room::SLOTS))).unwrap();
            let value = u8::try_from(draws.below(4)).unwrap();
            let option = u8::try_from(draws.below(6)).unwrap();
            let _ = host.set_slot_option(index, option, value, out);
        }
        3 => {
            let file = GameFile::new(&wide("map.scn"), 4096, 77, 33335).unwrap();
            host.choose_file(draws.below(2) == 0, file, out).unwrap();
        }
        4 => drop(host.say(0, &wide("ready?"), 0, out).unwrap()),
        5 if host.started() => host.cancel_start(out).unwrap(),
        5 => host.start(out).unwrap(),
        _ => {
            let saved = draws.below(2) == 0;
            host.with_room(|r, sink| r.set_game_type(saved, sink), out).unwrap();
        }
    }
}

/// One thing a joiner does at its screen.
fn guest_acts(guest: &mut LanGuest<'_>, draws: &mut Rng, out: &mut Wire) {
    match guest.phase() {
        Phase::Seated if draws.below(3) == 0 => {
            let _ = guest.ready(draws.below(2) == 0, out);
        }
        Phase::Seated if draws.below(2) == 0 => {
            let (option, value) = (draws.below(6), draws.below(4));
            let own = guest.room().own().unwrap_or(0);
            let (option, value) = (u8::try_from(option).unwrap(), u8::try_from(value).unwrap());
            let ask = |r: &mut room::Room, sink: &mut dyn room::Sink| {
                r.change_player_option(own, option, value, sink)
            };
            let _ = guest.with_room(ask, out);
        }
        Phase::Seated => {
            let _ = guest.chat(0, &wide("hi"), 0, out);
        }
        Phase::Started => {
            let _ = guest.connected(draws.below(2) == 0, out);
        }
        _ => {}
    }
}

/// Plays one lobby of `steps` steps; how many frames each side took and refused.
fn evening(seed: u64, steps: u32) -> (u32, u32) {
    let draws = &mut Rng::new(seed);
    let names: Vec<Vec<u8>> = (0..GUESTS).map(|g| wide(&std::format!("Guest{g}"))).collect();
    let mut host = LanHost::new(&wide("Host"), &wide("Game"), HOME, GENERATORS);
    let mut guests: Vec<Option<(u32, LanGuest<'_>)>> = (0..GUESTS).map(|_| None).collect();
    let (mut next, mut taken, mut refused) = (0, 0, 0);
    let mut seen: Vec<Vec<u8>> = Vec::new();
    for _ in 0..steps {
        let (mut from_host, mut to_host) = (Wire::default(), Vec::new());
        let at = draws.below(4) as usize;
        if draws.below(4) == 0 {
            host_acts(&mut host, draws, &mut from_host);
        }
        match &mut guests[at] {
            None => {
                let (mut guest, mut out) = (joiner(&names[at]), Wire::default());
                guest.connect(&mut out).unwrap();
                to_host.extend(out.0.into_iter().map(|(_, f)| (next, f)));
                guests[at] = Some((next, guest));
                next += 1;
            }
            Some((connection, _)) if draws.below(40) == 0 => {
                let _ = host.disconnect(*connection, &mut from_host);
                guests[at] = None;
            }
            Some((connection, guest)) => {
                let mut out = Wire::default();
                guest_acts(guest, draws, &mut out);
                to_host.extend(out.0.into_iter().map(|(_, f)| (*connection, f)));
            }
        }
        // A bad peer says again what it or another once said, whole or damaged.
        if !seen.is_empty() && draws.below(3) == 0 && next > 0 {
            let old = seen[draws.below(u32::try_from(seen.len()).unwrap()) as usize].clone();
            to_host.push((draws.below(next), old));
        }
        for (connection, frame) in to_host {
            let whole = next_frame(&frame).unwrap().unwrap();
            let (kind, body) = match draws.below(5) {
                0 => damage(draws, &frame),
                _ => (whole.kind, whole.body.to_vec()),
            };
            match host.receive(connection, kind, &body, HOME, &mut from_host) {
                Ok(_) => taken += 1,
                Err(_) => refused += 1,
            }
            seen.push(frame);
        }
        for (connection, frame) in from_host.0 {
            let whole = next_frame(&frame).unwrap().unwrap();
            let Some((_, guest)) =
                guests.iter_mut().flatten().find(|(number, _)| *number == connection)
            else {
                continue;
            };
            let (kind, body) = match draws.below(8) {
                0 => damage(draws, &frame),
                _ => (whole.kind, whole.body.to_vec()),
            };
            match guest.receive(kind, &body, &mut Wire::default()) {
                Ok(_) => taken += 1,
                Err(_) => refused += 1,
            }
        }
        seen.truncate(64);
        looked_at(host.room(), &names[0]);
        let _ = host.take_team_change();
        let _ = (host.connecting(), host.details(&mut [0; 1024]));
        let _ =
            host.ping_reply(&[draws.byte(), draws.edge_byte(), draws.edge_byte()], &mut [0; 1024]);
        for (_, guest) in guests.iter().flatten() {
            looked_at(guest.room(), &names[0]);
            let _ = (guest.connecting(), guest.client_ids().count());
        }
    }
    (taken, refused)
}

/// A thousand lobbies, each of three hundred steps: nothing that arrives ends a room, and the
/// noise was noise (some frames are refused) over talk that still goes on (most are taken).
#[test]
fn no_frame_ends_a_lobby() {
    let (mut taken, mut refused) = (0, 0);
    for seed in 0..1_000 {
        let (a, b) = evening(seed, 300);
        (taken, refused) = (taken + a, refused + b);
    }
    assert!(refused > 1_000, "{refused} refused");
    assert!(taken > 2 * refused, "{taken} taken, {refused} refused");
}

/// The readers of one message on their own, over bytes nobody's lobby made.
#[test]
fn no_body_stops_a_reader() {
    let draws = &mut Rng::new(7);
    for _ in 0..200_000 {
        let length = draws.below(80) as usize;
        let bytes: Vec<u8> = (0..length).map(|_| draws.edge_byte()).collect();
        let _ = original_won::decode(draws.edge_byte(), &bytes);
        let _ = original_won::decode_staging(&bytes);
        let _ = next_frame(&bytes);
        let _ = crate::original::read_broadcast(&bytes);
        let _ = crate::original::read_ping(&bytes);
        if let Ok(reply) = crate::original::read_ping_reply(&bytes) {
            let _ = original_won::Details::read(reply.details, GENERATORS);
        }
        let _ = original_won::Details::read(&bytes, GENERATORS);
    }
}
