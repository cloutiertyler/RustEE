//! Joining a game the original's way (`notes/network_transport.md` 6): the host's admission of
//! a connection request (0x22) and the result codes of its response (0x23), the client's
//! retries, and the version string and content checksum both sides compare.
//!
//! Pure state machines: time passes as an argument and messages go through the caller, so this
//! stays deterministic and the sockets stay at the edge.

/// The response results (`notes/network_transport.md` 6), in the order the host tests them.
pub const ACCEPTED: i32 = 1;
pub const NAME_TAKEN: i32 = 2;
pub const NO_ROOM: i32 = 3;
pub const WRONG_VERSION: i32 = 4;
pub const DIFFERENT_DATA: i32 = 8;
pub const ALREADY_STARTED: i32 = 0x2751;
/// The slot a refused response carries: none.
pub const NO_SLOT: u8 = 0xff;
/// Player slots a host fills (slot 0 is the world).
pub const PLAYER_SLOTS: u32 = 16;
/// The client's first wait for an answer, and each later one, in milliseconds.
pub const FIRST_WAIT_MS: u32 = 10_000;
pub const LATER_WAIT_MS: u32 = 5_000;
/// The longest player name compared, in bytes.
pub const NAME_BYTES_MAX: u32 = 64;

/// What the host knows when a request arrives.
#[derive(Clone, Copy, Debug)]
pub struct Host<'a> {
    pub version: &'a [u8],
    pub content: u32,
    /// Whether the game has started (the host's game-state byte).
    pub started: bool,
    /// Each player slot's name, or none when it is free (index 0 is slot 1).
    pub names: [Option<&'a [u8]>; PLAYER_SLOTS as usize],
}

/// A request's fields the host compares.
#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
    pub version: &'a [u8],
    pub content: u32,
    pub player: &'a [u8],
}

/// Whether two names are equal ignoring ASCII case (the original's `_mbsicmp` on names that
/// are ASCII).
fn same_name(a: &[u8], b: &[u8]) -> bool {
    let same = a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.eq_ignore_ascii_case(y));
    assert!(!same || a.len() == b.len(), "equal names have equal lengths");
    assert_eq!(same, a.eq_ignore_ascii_case(b), "agrees with the library's comparison");
    same
}

/// The host's answer to a request: the result and, when accepted, the first free slot (1 to
/// 16). The tests run in the original's order, so a wrong version is reported before anything
/// else.
pub fn admit(host: &Host<'_>, request: &Request<'_>) -> (i32, u8) {
    let answer = if request.version != host.version {
        (WRONG_VERSION, NO_SLOT)
    } else if request.content != host.content {
        (DIFFERENT_DATA, NO_SLOT)
    } else if host.started {
        (ALREADY_STARTED, NO_SLOT)
    } else if host.names.iter().flatten().any(|name| same_name(name, request.player)) {
        (NAME_TAKEN, NO_SLOT)
    } else {
        match host.names.iter().position(Option::is_none) {
            Some(free) => (ACCEPTED, u8::try_from(free + 1).expect("at most 16")),
            None => (NO_ROOM, NO_SLOT),
        }
    };
    assert!(answer.0 == ACCEPTED || answer.1 == NO_SLOT, "only an accepted client gets a slot");
    assert!(answer.0 != ACCEPTED || (1..=16).contains(&answer.1), "a player slot");
    let codes = [ACCEPTED, NAME_TAKEN, NO_ROOM, WRONG_VERSION, DIFFERENT_DATA, ALREADY_STARTED];
    assert!(codes.contains(&answer.0), "one of the original's results");
    answer
}

/// The client's side of joining.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Joining {
    /// Waiting for an answer: requests sent so far and the time since the last one.
    Waiting { sent: u32, waited_ms: u32 },
    /// Accepted into `slot`; the next communications tick it accepts is `tick`.
    Joined { slot: u8, tick: u32 },
    /// Refused with a result code.
    Refused { result: i32 },
    /// No answer after every attempt.
    GaveUp,
}

/// What the caller should do after [`Joining::elapse`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Wait,
    /// Send the connection request (again).
    Send,
    /// Stop: joined, refused or given up.
    Done,
}

impl Joining {
    /// A client about to send its first request.
    pub fn start() -> Joining {
        let joining = Joining::Waiting { sent: 0, waited_ms: 0 };
        assert!(matches!(joining, Joining::Waiting { sent: 0, .. }), "nothing sent yet");
        assert_ne!(joining, Joining::GaveUp, "not over before it starts");
        joining
    }

    /// Lets `elapsed_ms` pass: the first request goes at once, the second after 10 s without an
    /// answer, each later one after 5 s more, and after `attempts` requests the client gives
    /// up (`NESynchronousClient::Main`).
    pub fn elapse(&mut self, elapsed_ms: u32, attempts: u32) -> Step {
        assert!(attempts >= 1, "at least one request");
        let Joining::Waiting { sent, waited_ms } = *self else { return Step::Done };
        let waited_ms = waited_ms.saturating_add(elapsed_ms);
        let wait = if sent <= 1 { FIRST_WAIT_MS } else { LATER_WAIT_MS };
        let step = if sent == 0 || waited_ms >= wait {
            if sent >= attempts {
                *self = Joining::GaveUp;
                return Step::Done;
            }
            *self = Joining::Waiting { sent: sent + 1, waited_ms: 0 };
            Step::Send
        } else {
            *self = Joining::Waiting { sent, waited_ms };
            Step::Wait
        };
        assert!(matches!(self, Joining::Waiting { .. }), "still waiting while sending");
        assert!(matches!(*self, Joining::Waiting { sent, .. } if sent <= attempts), "bounded");
        assert!(step != Step::Send || matches!(self, Joining::Waiting { waited_ms: 0, .. }));
        step
    }

    /// Takes the host's response: a slot other than none is adopted, and an accepted client
    /// starts at the host's current tick (the original sets its counter to one before it).
    pub fn answer(&mut self, result: i32, slot: u8, tick: u32) {
        if !matches!(self, Joining::Waiting { .. }) {
            return;
        }
        *self = if result == ACCEPTED && slot != NO_SLOT {
            Joining::Joined { slot, tick }
        } else {
            Joining::Refused { result }
        };
        assert!(!matches!(self, Joining::Waiting { .. }), "any answer ends the wait");
        assert!(!matches!(self, Joining::Joined { slot: NO_SLOT, .. }), "joined into a slot");
        assert!(!matches!(*self, Joining::Joined { tick: t, .. } if t != tick), "the host's tick");
    }
}

/// Adds `bytes` to a content checksum: the 32-bit sum of every byte of the files the original
/// sums (its DLLs and its databases, scripts and models; ee:00534814).
pub fn content_sum(sum: u32, bytes: &[u8]) -> u32 {
    let total = bytes.iter().fold(sum, |acc, b| acc.wrapping_add(u32::from(*b)));
    assert!(!bytes.is_empty() || total == sum, "nothing added for no bytes");
    assert!(bytes.len() > 0x0100_0000 || bytes.len() * 255 >= total.wrapping_sub(sum) as usize);
    total
}

/// The version string: `base`, a dot and four digits of the checksum's low 13 bits
/// (`.%04d`), into `out`; its length.
pub fn version(base: &[u8], content: u32, out: &mut [u8]) -> Option<u32> {
    let suffix = content & 0x1fff;
    let digits = [
        b'0' + u8::try_from(suffix / 1000 % 10).expect("a digit"),
        b'0' + u8::try_from(suffix / 100 % 10).expect("a digit"),
        b'0' + u8::try_from(suffix / 10 % 10).expect("a digit"),
        b'0' + u8::try_from(suffix % 10).expect("a digit"),
    ];
    let length = base.len() + 5;
    let target = out.get_mut(..length)?;
    target[..base.len()].copy_from_slice(base);
    target[base.len()] = b'.';
    target[base.len() + 1..].copy_from_slice(&digits);
    assert!(suffix <= 8191, "13 bits");
    assert_eq!(target[base.len()], b'.', "the dot after the base");
    assert_eq!(target.len(), base.len() + 5, "the base, a dot and four digits");
    assert!(target[base.len() + 1..].iter().all(u8::is_ascii_digit), "four digits");
    u32::try_from(length).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host<'a>(names: &[&'a [u8]]) -> Host<'a> {
        let mut slots = [None; PLAYER_SLOTS as usize];
        for (slot, name) in slots.iter_mut().zip(names) {
            *slot = Some(*name);
        }
        Host { version: b"1.13.0042", content: 42, started: false, names: slots }
    }

    /// The host's tests run in order: version, data, started, name (any case), room; an
    /// accepted client gets the first free slot.
    #[test]
    fn the_host_admits_in_the_originals_order() {
        let open = host(&[b"Ada"]);
        let request = Request { version: b"1.13.0042", content: 42, player: b"Grace" };
        assert_eq!(admit(&open, &request), (ACCEPTED, 2));
        let wrong = Request { version: b"1.12.0042", content: 7, player: b"ada" };
        assert_eq!(admit(&open, &wrong), (WRONG_VERSION, NO_SLOT), "version first");
        assert_eq!(admit(&open, &Request { content: 7, ..request }), (DIFFERENT_DATA, NO_SLOT));
        let started = Host { started: true, ..open };
        assert_eq!(admit(&started, &request), (ALREADY_STARTED, NO_SLOT));
        assert_eq!(admit(&open, &Request { player: b"ADA", ..request }), (NAME_TAKEN, NO_SLOT));
        let names: [&[u8]; 16] = [
            b"a", b"b", b"c", b"d", b"e", b"f", b"g", b"h", b"i", b"j", b"k", b"l", b"m", b"n",
            b"o", b"p",
        ];
        assert_eq!(admit(&host(&names), &request), (NO_ROOM, NO_SLOT));
    }

    /// The client sends at once, again after 10 s, then every 5 s, and gives up after its
    /// attempts; an answer ends the wait, adopting the slot and the tick.
    #[test]
    fn the_client_retries_and_takes_its_slot() {
        let mut joining = Joining::start();
        assert_eq!(joining.elapse(0, 3), Step::Send);
        assert_eq!(joining.elapse(9_999, 3), Step::Wait);
        assert_eq!(joining.elapse(1, 3), Step::Send, "10 s after the first");
        assert_eq!(joining.elapse(4_999, 3), Step::Wait);
        assert_eq!(joining.elapse(1, 3), Step::Send, "5 s after the second");
        assert_eq!(joining.elapse(5_000, 3), Step::Done, "three attempts made");
        assert_eq!(joining, Joining::GaveUp);
        let mut answered = Joining::start();
        answered.elapse(0, 3);
        answered.answer(ACCEPTED, 4, 120);
        assert_eq!(answered, Joining::Joined { slot: 4, tick: 120 });
        let mut refused = Joining::start();
        refused.answer(NAME_TAKEN, NO_SLOT, 0);
        assert_eq!(refused, Joining::Refused { result: NAME_TAKEN });
    }

    /// The checksum sums bytes with wrapping, and the version string appends four digits of
    /// its low 13 bits.
    #[test]
    fn checksum_and_version() {
        assert_eq!(content_sum(0, &[1, 2, 255]), 258);
        assert_eq!(content_sum(u32::MAX, &[2]), 1, "wraps");
        let mut out = [0u8; 16];
        let length = version(b"1.13", 0x2000 + 42, &mut out).unwrap();
        assert_eq!(&out[..length as usize], b"1.13.0042");
        assert_eq!(version(b"1.13", 8191, &mut out[..8]), None, "too small a buffer");
    }
}
