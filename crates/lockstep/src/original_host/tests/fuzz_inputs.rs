//! Malformed input to the puppet host: a datagram the client never sent, or one it did send
//! with a byte wrong, cut short or padded, must come back as `Err` or be dropped, never a
//! panic, in every phase (`Puppet::receive`, which opens it as 004b0cbe's reader does).
//! Inputs are seeded, so a failure replays from its seed.

use super::*;
use crate::fuzz::{Rng, mutate};

const PHASES: [Phase; 7] = [
    Phase::Listening,
    Phase::Lobby,
    Phase::Loading,
    Phase::MainScreen,
    Phase::Starting,
    Phase::Playing,
    Phase::Done,
];

/// Every datagram a clean run delivers to the puppet, in order: the client's real traffic.
fn recorded() -> Vec<Vec<u8>> {
    let mut puppet = Puppet::new(config(6));
    let mut client = Synthetic::new(b"Probe", b"1.13.0042", 42);
    let mut stand = Stand::default();
    let mut inbox: Vec<Vec<u8>> = Vec::new();
    let mut first = Outbox::default();
    client.connect(&mut first);
    inbox.extend(first.iter().map(<[u8]>::to_vec));
    let mut heard = Vec::new();
    for _ in 0..2_000 {
        let mut out = Outbox::default();
        match inbox.pop() {
            Some(datagram) => {
                puppet.receive(&datagram, b"10.0.0.2", &mut out).unwrap();
                heard.push(datagram);
            }
            None => {
                puppet.elapse(250, &mut out);
            }
        }
        if puppet.done() {
            assert!(heard.len() > 8, "a join, a load, a start and ticks: {}", heard.len());
            return heard;
        }
        inbox.extend(to_client(&mut client, &mut stand, &out));
    }
    panic!("the puppet never finished");
}

/// Random datagrams, with every type byte in turn, are received in each phase: an error or
/// an event, and the outbox and phase invariants `receive` asserts hold afterwards.
#[test]
fn random_datagrams_never_panic_in_any_phase() {
    for phase in PHASES {
        for seed in 0..40 {
            let mut rng = Rng::new(seed);
            for kind in 0..=255u8 {
                let mut puppet = Puppet::new(config(4));
                puppet.phase = phase;
                let mut datagram = rng.bytes(80);
                if datagram.len() < 2 {
                    datagram.resize(2, 0);
                }
                datagram[1] = kind;
                let address = rng.bytes(100);
                let mut out = Outbox::default();
                let _ = puppet.receive(&datagram, &address, &mut out);
                puppet.elapse(rng.below(5000), &mut out);
            }
        }
    }
}

/// The client's real traffic with a few bytes wrong, cut or added, delivered in order with
/// time passing between, to a puppet that is part-way through its game each time.
#[test]
fn mutated_client_traffic_never_panics() {
    let traffic = recorded();
    for seed in 0..1500 {
        let mut rng = Rng::new(1000 + seed);
        let mut puppet = Puppet::new(config(6));
        for datagram in &traffic {
            let mutant =
                if rng.below(3) == 0 { datagram.clone() } else { mutate(&mut rng, datagram) };
            let mut out = Outbox::default();
            let _ = puppet.receive(&mutant, b"10.0.0.2", &mut out);
            let mut out = Outbox::default();
            puppet.elapse(rng.below(1500), &mut out);
        }
    }
}

/// Every prefix of every real datagram, at the point of the conversation it belongs to,
/// is a short read: refused or dropped.
#[test]
fn every_truncation_of_real_traffic_is_refused_or_dropped() {
    let traffic = recorded();
    let mut puppet = Puppet::new(config(6));
    for datagram in &traffic {
        for length in 0..datagram.len() {
            let mut copy = puppet.clone();
            let mut out = Outbox::default();
            let _ = copy.receive(&datagram[..length], b"10.0.0.2", &mut out);
        }
        let mut out = Outbox::default();
        puppet.receive(datagram, b"10.0.0.2", &mut out).unwrap();
        let mut out = Outbox::default();
        puppet.elapse(250, &mut out);
    }
}

/// A datagram with no type byte is a truncation error, not a read past the end.
#[test]
fn a_datagram_with_no_type_is_truncated() {
    let mut puppet = Puppet::new(config(2));
    let mut out = Outbox::default();
    for datagram in [&[][..], &[0][..]] {
        let result = puppet.receive(datagram, b"", &mut out);
        assert_eq!(result, Err(Error::Message(engine::Error::Truncated)));
    }
    assert_eq!(out.count, 0, "nothing answered");
}
