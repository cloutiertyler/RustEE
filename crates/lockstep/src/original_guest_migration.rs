//! The port as a client when the original host drops: noticing it, the election and the
//! reconnection, timed as `NESynchronousClient` and `EEClient` time them
//! (`notes/network_messages.md` 7, `notes/network_transport.md` 7). The election itself and the
//! new host's side are `original_migration`; the messages are `original_guest`'s.
//!
//! - **Silence** ([`Silence`], `NESynchronousClient::Receive` lle:10052d3f): the receive thread
//!   waits in slices of 10 s. A slice with no datagram adds 10 s to a count; under 75 s it warns
//!   with the time left; at 75 s or more (the eighth silent slice, 80 s), if the client is
//!   connected and a communications tick has arrived, the host is lost; either way the count
//!   starts again. Any datagram clears the count and the slice. NeoEE's DLL has slices of 5 s
//!   and a limit of 25 s there (10052d5b, 10053127), which a client claiming NeoEE keeps too
//!   ([`Silence::neoee`]): the survivors of a lost host must lose it together, since whoever
//!   they elect waits 20 s for the others.
//! - **Losing the host** ([`Lost`], `EEClient::HandleConnectionLost` 004b0b74): in a game, it
//!   waits [`LOST_PAUSE_MS`], then the election runs once the owed physics ticks have run.
//! - **A client** waits [`CLIENT_WAIT_MS`] and connects to the chosen player's address with its
//!   reconnection request (`Guest::reconnect`).
//! - **The new host**, when this client is chosen, waits for the others; with nobody to wait
//!   for, it resumes at once and plays on alone.

pub use crate::original_migration::{CLIENT_WAIT_MS, LOST_PAUSE_MS, Outcome};

/// The receive thread's wait.
pub const SLICE_MS: u32 = 10_000;
/// Silence that loses the host.
pub const LOST_MS: u32 = 75_000;
/// NeoEE's wait and silence.
pub const NEOEE_SLICE_MS: u32 = 5_000;
pub const NEOEE_LOST_MS: u32 = 25_000;

/// How often the reconnection request goes again while the new host has not answered, and how
/// long it is asked before it is lost as the first host was, and the election runs again without
/// it: past the new host's own 20 s wait, whoever is not back is out of the game. **[port: the original connects first and sends its request once over that
/// connection; the port's one datagram can be lost]**
pub const RECONNECT_RESEND_MS: u32 = 3_000;
pub const RECONNECT_LONGEST_MS: u32 = 30_000;

const _: () = assert!(LOST_MS % SLICE_MS != 0, "the eighth slice crosses it: 80 s");
const _: () = assert!(NEOEE_LOST_MS == 5 * NEOEE_SLICE_MS, "the fifth slice meets it: 25 s");

/// What a stretch of silence came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quiet {
    /// Nothing yet.
    Waiting,
    /// A silent slice ended: the time left before the host is lost (the warning hook).
    Warn { left_ms: u32 },
    /// The host is lost.
    Lost,
}

/// The silence since the host's last datagram.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Silence {
    /// The wait, and the silence that loses the host: base 1.13's or NeoEE's.
    wait_ms: u32,
    lost_ms: u32,
    /// Time into the current slice.
    slice_ms: u32,
    /// Silent slices counted, as milliseconds (`local_14`).
    counted_ms: u32,
}

impl Default for Silence {
    /// Base 1.13's times.
    fn default() -> Silence {
        Silence { wait_ms: SLICE_MS, lost_ms: LOST_MS, slice_ms: 0, counted_ms: 0 }
    }
}

impl Silence {
    /// NeoEE's times.
    pub fn neoee() -> Silence {
        Silence { wait_ms: NEOEE_SLICE_MS, lost_ms: NEOEE_LOST_MS, ..Silence::default() }
    }

    /// A datagram arrived.
    pub fn heard(&mut self) {
        (self.slice_ms, self.counted_ms) = (0, 0);
        assert!(self.wait_ms > 0, "a wait");
        assert_eq!(self.counted_ms, 0, "cleared");
    }

    /// `elapsed_ms` of silence passed. `ticking` is whether the client is connected and a
    /// communications tick has arrived (`+0x64` and `+0xc0`); the original also excuses a
    /// state its vtable `+0x3c` names **[gap]**.
    pub fn elapse(&mut self, elapsed_ms: u32, ticking: bool) -> Quiet {
        self.slice_ms = self.slice_ms.saturating_add(elapsed_ms);
        let mut quiet = Quiet::Waiting;
        // Bounded: a long stretch ends at the first loss, as the thread acts on each slice.
        for _ in 0..self.lost_ms / self.wait_ms + 1 {
            if self.slice_ms < self.wait_ms {
                break;
            }
            self.slice_ms -= self.wait_ms;
            self.counted_ms += self.wait_ms;
            if self.counted_ms < self.lost_ms {
                quiet = Quiet::Warn { left_ms: self.lost_ms - self.counted_ms };
                continue;
            }
            self.counted_ms = 0;
            if ticking {
                return Quiet::Lost;
            }
        }
        assert!(self.counted_ms < self.lost_ms, "the count starts again at the limit");
        quiet
    }
}

/// Where the client stands after losing the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Keep waiting.
    Wait,
    /// Run the election now (after the owed physics ticks): `Guest::elect`.
    Elect,
    /// Connect to the chosen world player's address and send the reconnection request.
    Connect { player: u8 },
    /// The new host never answered and is lost too: elect again ([`Lost::start`]), which ends
    /// with this client alone, as each election leaves out the host just lost.
    GiveUp,
}

/// The client's way from losing the host to reconnecting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lost {
    /// `HandleConnectionLost`'s pause before the election is queued.
    Pausing { waited_ms: u32 },
    /// Elected another host: the wait before connecting to it.
    Waiting { player: u8, waited_ms: u32 },
    /// The request went; the new host's answer is awaited.
    Connecting { player: u8, waited_ms: u32, asked_ms: u32 },
    /// This peer is the new host.
    Hosting { reconnects: u8 },
}

impl Lost {
    pub fn start() -> Lost {
        Lost::Pausing { waited_ms: 0 }
    }

    /// The election's result.
    pub fn elected(&mut self, outcome: Outcome) {
        assert!(matches!(self, Lost::Pausing { .. }), "elected once, after the pause");
        *self = match outcome {
            Outcome::Join { player } => Lost::Waiting { player, waited_ms: 0 },
            Outcome::Host { reconnects } => Lost::Hosting { reconnects },
        };
        assert!(!matches!(self, Lost::Pausing { .. }), "past the election");
    }

    /// `elapsed_ms` passed.
    pub fn elapse(&mut self, elapsed_ms: u32) -> Step {
        let step = match *self {
            Lost::Pausing { waited_ms } => {
                let waited_ms = waited_ms.saturating_add(elapsed_ms);
                *self = Lost::Pausing { waited_ms };
                if waited_ms >= LOST_PAUSE_MS { Step::Elect } else { Step::Wait }
            }
            Lost::Waiting { player, waited_ms } => {
                let waited_ms = waited_ms.saturating_add(elapsed_ms);
                if waited_ms >= CLIENT_WAIT_MS {
                    *self = Lost::Connecting { player, waited_ms: 0, asked_ms: 0 };
                    Step::Connect { player }
                } else {
                    *self = Lost::Waiting { player, waited_ms };
                    Step::Wait
                }
            }
            Lost::Connecting { player, waited_ms, asked_ms } => {
                let (waited_ms, asked_ms) =
                    (waited_ms.saturating_add(elapsed_ms), asked_ms.saturating_add(elapsed_ms));
                let again = waited_ms >= RECONNECT_RESEND_MS;
                let waited_ms = if again { 0 } else { waited_ms };
                *self = Lost::Connecting { player, waited_ms, asked_ms };
                match again {
                    _ if asked_ms >= RECONNECT_LONGEST_MS => Step::GiveUp,
                    true => Step::Connect { player },
                    false => Step::Wait,
                }
            }
            Lost::Hosting { .. } => Step::Wait,
        };
        assert!(step != Step::Elect || matches!(self, Lost::Pausing { .. }), "elects once paused");
        assert!(!matches!(step, Step::Connect { .. }) || matches!(self, Lost::Connecting { .. }));
        step
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// NeoEE's client warns after 5, 10, 15 and 20 s and loses the host at 25 s; what it hears
    /// starts the count again and keeps its times.
    #[test]
    fn neoees_silence_loses_the_host_at_25_seconds() {
        let mut silence = Silence::neoee();
        for _ in 0..2 {
            assert_eq!(silence.elapse(4_999, true), Quiet::Waiting);
            assert_eq!(silence.elapse(1, true), Quiet::Warn { left_ms: 20_000 });
            for left_ms in [15_000, 10_000, 5_000] {
                assert_eq!(silence.elapse(5_000, true), Quiet::Warn { left_ms });
            }
            silence.heard();
        }
        assert_eq!(silence.elapse(24_999, true), Quiet::Warn { left_ms: 5_000 });
        assert_eq!(silence.elapse(1, true), Quiet::Lost, "25 s");
    }

    /// Seven silent slices warn with the time left; the eighth (80 s) loses a ticking host
    /// and starts the count again; a datagram clears it; a client not yet ticking only counts.
    #[test]
    fn silence_loses_the_host_on_the_eighth_slice() {
        let mut silence = Silence::default();
        assert_eq!(silence.elapse(9_999, true), Quiet::Waiting);
        assert_eq!(silence.elapse(1, true), Quiet::Warn { left_ms: 65_000 });
        for left in [55_000, 45_000, 35_000, 25_000, 15_000, 5_000] {
            assert_eq!(silence.elapse(SLICE_MS, true), Quiet::Warn { left_ms: left });
        }
        assert_eq!(silence.elapse(SLICE_MS, true), Quiet::Lost, "80 s");
        assert_eq!(silence.elapse(SLICE_MS, true), Quiet::Warn { left_ms: 65_000 }, "again");
        silence.heard();
        assert_eq!(silence.elapse(SLICE_MS - 1, true), Quiet::Waiting, "cleared");
        let mut idle = Silence::default();
        assert_ne!(idle.elapse(80_000, false), Quiet::Lost, "not ticking: no loss");
    }

    /// The pause, the election, the client's 7 s wait, then the request, again every 3 s until
    /// 30 s have passed without an answer.
    #[test]
    fn a_client_waits_then_asks_until_it_gives_up() {
        let mut lost = Lost::start();
        assert_eq!(lost.elapse(499), Step::Wait);
        assert_eq!(lost.elapse(1), Step::Elect, "after 500 ms");
        lost.elected(Outcome::Join { player: 3 });
        assert_eq!(lost.elapse(6_999), Step::Wait);
        assert_eq!(lost.elapse(1), Step::Connect { player: 3 }, "after 7 s");
        for _ in 0..9 {
            assert_eq!(lost.elapse(2_999), Step::Wait);
            assert_eq!(lost.elapse(1), Step::Connect { player: 3 }, "asked again");
        }
        assert_eq!(lost.elapse(3_000), Step::GiveUp, "30 s without an answer");
        let mut hosting = Lost::start();
        hosting.elected(Outcome::Host { reconnects: 0 });
        assert_eq!(hosting, Lost::Hosting { reconnects: 0 });
    }
}
