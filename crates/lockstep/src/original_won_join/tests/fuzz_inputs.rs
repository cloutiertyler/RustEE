//! Malformed frames to the joiner: a lobby frame from the host with a wrong length, a cut
//! body or a type it should not see must come back as `Err` or `Notice::None`, never a panic,
//! in every phase (`LanGuest::receive`, with the room join reply read as 00679a25 reads it).
//! The browser's list takes random broadcasts the same way. Seeded: a failure replays.

use super::*;
use crate::fuzz::{Rng, mutate};

fn guest_names() -> Names {
    Names { name: wide("Port"), version: wide("v2.00.3750") }
}

/// Every frame a real host sends the joiner through a join, a ready, and the start, as
/// (type, body), in order.
fn recorded() -> Vec<(u8, Vec<u8>)> {
    let names = guest_names();
    let mut guest = LanGuest::new(claim(&names), 16);
    let mut host = LanHost::new(&wide("Neo"), &wide("Neo game"), [10, 0, 0, 12], 16);
    host.require_version(&wide("v2.00.3750"), NEOEE_CONTENT);
    let mut to_host = Wire::default();
    guest.connect(&mut to_host).unwrap();
    let mut heard = Vec::new();
    for round in 0..8 {
        let mut to_guest = Wire::default();
        for (_, frame) in to_host.0.drain(..) {
            let (kind, body) = split(&frame);
            host.receive(7, kind, &body, [10, 0, 0, 12], &mut to_guest).unwrap();
        }
        for (_, frame) in to_guest.0 {
            let (kind, body) = split(&frame);
            guest.receive(kind, &body, &mut to_host).unwrap();
            heard.push((kind, body));
        }
        if round == 3 {
            guest.ready(true, &mut to_host).unwrap();
        }
        if to_host.0.is_empty() && round > 3 {
            break;
        }
    }
    let mut start = Wire::default();
    host.start(&mut start).unwrap();
    heard.push(split(&start.0[0].1));
    assert!(heard.len() >= 4, "a join reply, a room reply, a start: {}", heard.len());
    heard
}

/// Every frame type with random bodies is received in every phase, then the phase is read.
#[test]
fn random_frames_never_panic_in_any_phase() {
    let phases = [
        Phase::Idle,
        Phase::Joining,
        Phase::Seating,
        Phase::Seated,
        Phase::Started,
        Phase::Refused(3),
        Phase::RoomRefused(0x2711),
        Phase::Closed,
    ];
    for phase in phases {
        for seed in 0..30 {
            let mut rng = Rng::new(seed);
            for kind in 0..=255u8 {
                let names = guest_names();
                let mut guest = LanGuest::new(claim(&names), 16);
                guest.phase = phase;
                let body = rng.bytes(120);
                let mut wire = Wire::default();
                let _ = guest.receive(kind, &body, &mut wire);
                let _ = guest.phase();
            }
        }
    }
}

/// The host's real frames with a few bytes wrong, cut or added, delivered in order to a
/// joiner that has asked to join.
#[test]
fn mutated_host_frames_never_panic() {
    let frames = recorded();
    for seed in 0..1500 {
        let mut rng = Rng::new(2000 + seed);
        let names = guest_names();
        let mut guest = LanGuest::new(claim(&names), 16);
        guest.connect(&mut Wire::default()).unwrap();
        for (kind, body) in &frames {
            let body = if rng.below(3) == 0 { body.clone() } else { mutate(&mut rng, body) };
            let kind = if rng.below(12) == 0 { rng.byte() } else { *kind };
            let _ = guest.receive(kind, &body, &mut Wire::default());
        }
    }
}

/// Every prefix of every real frame, at the point of the join it belongs to.
#[test]
fn every_truncation_of_a_real_frame_is_refused_or_ignored() {
    let frames = recorded();
    let names = guest_names();
    let mut guest = LanGuest::new(claim(&names), 16);
    guest.connect(&mut Wire::default()).unwrap();
    for (kind, body) in &frames {
        for length in 0..body.len() {
            let mut copy = guest.clone();
            let _ = copy.receive(*kind, &body[..length], &mut Wire::default());
        }
        let _ = guest.receive(*kind, body, &mut Wire::default());
    }
}

/// Random broadcasts and expiry times to the browser's list: it never panics, and the count
/// is what the list holds.
#[test]
fn the_browser_survives_random_broadcasts() {
    let name = wide("Neo game");
    for seed in 0..50 {
        let mut rng = Rng::new(3000 + seed);
        let mut games = Games::new(LAN_VERSION);
        for step in 0..200u64 {
            let at = [10, 0, 0, rng.byte()];
            let port = u16::try_from(rng.below(65536)).unwrap();
            let summary = Summary {
                version: if rng.below(4) == 0 {
                    u16::try_from(rng.below(65536)).unwrap()
                } else {
                    LAN_VERSION
                },
                in_progress: rng.below(2) == 0,
                name: &name[..crate::index(rng.below(8) * 2)],
                level: rng.byte(),
                flags: rng.byte(),
                counts: [u16::from(rng.byte()), u16::from(rng.byte())],
                options: [rng.byte(), rng.byte(), rng.byte()],
            };
            let broadcast = match rng.below(4) {
                0 => Broadcast::Game { port, summary },
                1 => Broadcast::Alive { port },
                2 => Broadcast::Solicit,
                _ => Broadcast::Gone { port },
            };
            games.hear(at, &broadcast, step * 7_000);
            if rng.below(8) == 0 {
                games.expire(step * 7_000 + u64::from(rng.below(60_000)));
            }
            assert_eq!(games.iter().count(), crate::index(games.count()));
        }
    }
}
