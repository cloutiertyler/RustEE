//! What a LAN game's network did lately, kept so that an out of sync can be explained: every
//! datagram as it was opened and as it was sent (a tick sent again is there again), and this
//! peer's own checksum of each tick with the terms that are not the units'. At an out of sync
//! the last communications ticks of it are written as text ([`History::report`]), to lay beside
//! the dump the original writes. It is only a record: nothing in the game reads it.

use lockstep::original_engine::{self as engine, Engine};
use lockstep::original_game;
use std::collections::VecDeque;
use std::fmt::Write;
use std::net::SocketAddr;
use std::time::Instant;

/// The entries kept: some hundreds of communications ticks of eight peers.
const ENTRIES_MAX: usize = 8192;
/// The communications ticks before the one voted on that a report tells of.
pub const REPORT_TICKS: u32 = 24;

/// This peer's checksum of a communications tick, taken as the tick was opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sum {
    /// The communications tick, and the physics ticks the world had run.
    pub number: u32,
    pub world_tick: u32,
    pub value: u32,
    /// The generator's state and the messages executed, both terms of `value`.
    pub random: u32,
    pub messages: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Entry {
    Received { peer: SocketAddr, bytes: Vec<u8> },
    Sent { peer: SocketAddr, bytes: Vec<u8> },
    Sum(Sum),
}

/// The record of one game socket.
#[derive(Debug)]
pub struct History {
    since: Instant,
    entries: VecDeque<(u64, Entry)>,
}

impl Default for History {
    fn default() -> History {
        const _: () = assert!(ENTRIES_MAX > 0);
        const _: () = assert!(REPORT_TICKS >= 20);
        History { since: Instant::now(), entries: VecDeque::new() }
    }
}

impl History {
    fn keep(&mut self, entry: Entry) {
        if self.entries.len() == ENTRIES_MAX {
            self.entries.pop_front();
        }
        let at = u64::try_from(self.since.elapsed().as_millis()).unwrap_or(u64::MAX);
        assert!(self.entries.back().is_none_or(|(last, _)| *last <= at), "in order");
        self.entries.push_back((at, entry));
        assert!(!self.entries.is_empty(), "kept");
        assert!(self.entries.len() <= ENTRIES_MAX, "bounded");
    }

    /// An opened datagram from `peer`.
    pub fn received(&mut self, peer: SocketAddr, datagram: &[u8]) {
        assert!(peer.port() != 0, "an address that wrote");
        assert!(!datagram.is_empty(), "opened, so not empty");
        self.keep(Entry::Received { peer, bytes: datagram.to_vec() });
    }

    /// A datagram for `peer`, before it is sealed.
    pub fn sent(&mut self, peer: SocketAddr, datagram: &[u8]) {
        assert!(peer.port() != 0, "an address to write to");
        assert!(!datagram.is_empty(), "a datagram");
        self.keep(Entry::Sent { peer, bytes: datagram.to_vec() });
    }

    /// This peer's own checksum.
    pub fn summed(&mut self, sum: Sum) {
        assert!(sum.number > 0, "ticks count from 1");
        self.keep(Entry::Sum(sum));
        assert!(matches!(self.entries.back(), Some((_, Entry::Sum(_)))), "kept last");
    }

    /// Every peer's checksum of tick `number`, a line each: this one's and those reported.
    pub fn values(&self, number: u32) -> String {
        let mut text = format!("out of sync at communications tick {number}\n");
        for (_, entry) in &self.entries {
            match entry {
                Entry::Sum(sum) if sum.number == number => {
                    let _ = writeln!(text, "  this peer: {:#010x}", sum.value);
                }
                Entry::Received { peer, bytes } => match engine::decode(bytes) {
                    Ok((_, Engine::WorldChecksumResponse { first, second })) if first == number => {
                        let _ = writeln!(text, "  {peer}: {second:#010x}");
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        assert!(text.starts_with("out of sync"), "what it is of");
        assert!(text.ends_with('\n'), "whole lines");
        text
    }

    /// The record as text from [`REPORT_TICKS`] ticks before `number`, the one found out of
    /// sync: [`History::values`], then everything in order.
    pub fn report(&self, number: u32) -> String {
        let mut text = self.values(number);
        let first = number.saturating_sub(REPORT_TICKS);
        assert!(first <= number, "a window up to the tick");
        let from = self.entries.iter().position(|(_, entry)| tick_of(entry) >= Some(first));
        for (at, entry) in self.entries.iter().skip(from.unwrap_or(0)) {
            let _ = write!(text, "{:>6}.{:03} ", at / 1000, at % 1000);
            match entry {
                Entry::Received { peer, bytes } => {
                    let _ = write!(text, "from {peer} ");
                    tell(&mut text, bytes);
                }
                Entry::Sent { peer, bytes } => {
                    let _ = write!(text, "to {peer} ");
                    tell(&mut text, bytes);
                }
                Entry::Sum(sum) => {
                    let Sum { number, world_tick, value, random, messages } = sum;
                    let _ = writeln!(
                        text,
                        "own checksum of tick {number}: {value:#010x} (physics tick \
                         {world_tick}, generator {random:#010x}, messages {messages})"
                    );
                }
            }
        }
        assert!(text.ends_with('\n'), "whole lines");
        assert!(self.entries.len() <= ENTRIES_MAX, "bounded");
        text
    }
}

/// The number of the communications tick an entry carries, or is this peer's checksum of.
fn tick_of(entry: &Entry) -> Option<u32> {
    if let Entry::Received { bytes, .. } | Entry::Sent { bytes, .. } = entry {
        assert!(!bytes.is_empty(), "only whole datagrams are kept");
    }
    match entry {
        Entry::Sum(sum) => Some(sum.number),
        Entry::Received { bytes, .. } | Entry::Sent { bytes, .. } => match engine::decode(bytes) {
            Ok((_, Engine::Tick { number, .. })) => Some(number),
            _ => None,
        },
    }
}

/// One datagram as a line, and a line for each input it carries.
fn tell(text: &mut String, bytes: &[u8]) {
    assert!(text.ends_with(' '), "after its time and peer");
    let (count, mut rest) = match engine::decode(bytes) {
        Ok((_, Engine::Tick { number, ticks, unread, checksum, dump, count, messages })) => {
            let _ = writeln!(
                text,
                "tick {number}: grants {ticks} rate {unread} checksum {checksum} dump {dump} \
                 inputs {count}"
            );
            (count, messages)
        }
        Ok((_, Engine::TickResponse { number, count, messages, .. })) => {
            let _ = writeln!(text, "answer to tick {number}: inputs {count}");
            (count, messages)
        }
        Ok((_, Engine::WorldChecksumResponse { first, second })) => {
            let _ = writeln!(text, "checksum of tick {first}: {second:#010x}");
            (0, &[][..])
        }
        _ => {
            let _ = writeln!(text, "{bytes:02x?}");
            (0, &[][..])
        }
    };
    for _ in 0..count {
        let Ok((input, after)) = original_game::next(rest) else {
            let _ = writeln!(text, "           unread {rest:02x?}");
            break;
        };
        let _ = writeln!(text, "           input {input:02x?}");
        rest = after;
    }
    assert!(text.ends_with('\n'), "whole lines");
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockstep::original_engine::{EVERYONE, FROM_HOST, Route};

    fn bytes_of(message: &Engine<'_>) -> Vec<u8> {
        let mut out = [0u8; 576];
        let route = Route { for_slot: EVERYONE, from_slot: FROM_HOST };
        let length = engine::encode(route, message, &mut out).unwrap();
        out[..usize::try_from(length).unwrap()].to_vec()
    }

    /// The report opens with every value of the tick voted on, tells each order as received and
    /// as sent, a tick sent twice twice, and leaves out what is older than its window.
    #[test]
    fn a_report_tells_the_values_and_the_orders_both_ways() {
        let peer: SocketAddr = "10.0.0.2:5000".parse().unwrap();
        let mut order = [0u8; 32];
        let fields = lockstep::original_messages::Fields::new(0xa1, 1, &[0]).unwrap();
        let length = lockstep::original_messages::encode(&fields, &mut order).unwrap();
        let order = &order[..usize::try_from(length).unwrap()];
        let tick = |number| {
            bytes_of(&Engine::Tick {
                number,
                ticks: 7,
                unread: 20,
                checksum: true,
                dump: false,
                count: 1,
                messages: order,
            })
        };
        let mut history = History::default();
        history.sent(peer, &tick(10));
        history.sent(peer, &tick(99));
        history.received(peer, order);
        history.sent(peer, &tick(99));
        let sum = Sum { number: 99, world_tick: 693, value: 0xab, random: 5, messages: 3 };
        history.summed(sum);
        let report = Engine::WorldChecksumResponse { first: 99, second: 0xcd };
        history.received(peer, &bytes_of(&report));
        let text = history.report(99);
        assert!(text.contains("  this peer: 0x000000ab\n  10.0.0.2:5000: 0x000000cd\n"), "{text}");
        assert_eq!(text.matches("to 10.0.0.2:5000 tick 99: grants 7 rate 20").count(), 2);
        assert_eq!(text.matches(&format!("input {order:02x?}")).count(), 2, "{text}");
        assert!(text.contains(&format!("from {peer} {order:02x?}")), "{text}");
        assert!(text.contains("generator 0x00000005, messages 3"), "{text}");
        assert!(!text.contains("tick 10:"), "older than the window: {text}");
    }

    /// The record is bounded, the oldest going first, and noise in it is told as bytes.
    #[test]
    fn the_record_is_bounded_and_takes_any_bytes() {
        let peer: SocketAddr = "10.0.0.2:5000".parse().unwrap();
        let mut history = History::default();
        for at in 0..ENTRIES_MAX + 5 {
            history.received(peer, &[0, 0xee, u8::try_from(at % 251).unwrap()]);
        }
        assert_eq!(history.entries.len(), ENTRIES_MAX);
        history.received(peer, &[0]);
        assert!(history.report(3).lines().count() > ENTRIES_MAX, "every entry a line");
    }
}
