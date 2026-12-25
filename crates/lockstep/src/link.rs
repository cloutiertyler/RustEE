//! Keeping a connection: the client's silence timeout, its connection retries, and the host's
//! wait for a dropped player to reconnect (`notes/network_transport.md` 6 and 7).
//!
//! - **Silence** (`NESynchronousClient::Receive`, sure): the client waits in 10 s slices; each
//!   slice with nothing heard adds 10 s, warning with the time left, and once the count reaches
//!   75 s (the eighth slice) the host is lost, but only after a turn has arrived. Anything
//!   heard resets the count; the host's heartbeats exist to reset it.
//! - **Retries** (`NESynchronousClient::Main`, sure): a request unanswered for 10 s is sent
//!   again, then every 5 s, up to a number of attempts (`SetMaxNumConnectionTrys`, whose value
//!   is a gap; the port allows [`CONNECTION_TRIES_MAX`]).
//! - **Reconnects** (likely): the host keeps a dropped player's slot for 20 s
//!   (`StartWaitingForReconnects`); a player not back by then is removed.
//!
//! Pure: the caller passes the time in milliseconds.

use game::world::PLAYER_COUNT_MAX;

pub const SILENCE_SLICE_MS: u64 = 10_000;
pub const SILENCE_LIMIT_MS: u64 = 75_000;
pub const RETRY_FIRST_MS: u64 = 10_000;
pub const RETRY_AGAIN_MS: u64 = 5_000;
/// Connection attempts before giving up (the port's choice: about 45 s of trying).
pub const CONNECTION_TRIES_MAX: u32 = 8;
pub const RECONNECT_WINDOW_MS: u64 = 20_000;

const _: () = assert!(SILENCE_LIMIT_MS > SILENCE_SLICE_MS);
const _: () = assert!(RETRY_AGAIN_MS < RETRY_FIRST_MS);

/// What the client's silence amounts to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quiet {
    Fine,
    /// Silent for a slice or more; the host is lost in `left_ms` more.
    Warn {
        left_ms: u64,
    },
    /// The host has been silent too long.
    Lost,
}

/// The client's silence timer.
#[derive(Clone, Copy, Debug)]
pub struct Silence {
    heard_ms: u64,
    turned: bool,
}

impl Silence {
    pub fn new(now_ms: u64) -> Silence {
        let silence = Silence { heard_ms: now_ms, turned: false };
        assert!(!silence.turned, "no turn yet");
        assert_eq!(silence.heard_ms, now_ms);
        silence
    }

    /// Something arrived from the host at `now_ms`; `turn` when it was a turn.
    pub fn heard(&mut self, now_ms: u64, turn: bool) {
        assert!(now_ms >= self.heard_ms, "time runs forward");
        let turned = self.turned;
        self.heard_ms = now_ms;
        self.turned |= turn;
        assert!(self.turned || !turned, "a turn is never forgotten");
        assert!(self.turned || !turn, "a turn is remembered");
    }

    pub fn poll(&self, now_ms: u64) -> Quiet {
        assert!(now_ms >= self.heard_ms, "time runs forward");
        let silent = (now_ms - self.heard_ms) / SILENCE_SLICE_MS * SILENCE_SLICE_MS;
        let quiet = match silent {
            0 => Quiet::Fine,
            _ if silent < SILENCE_LIMIT_MS => Quiet::Warn { left_ms: SILENCE_LIMIT_MS - silent },
            // Before the game runs, silence is excused.
            _ if !self.turned => Quiet::Warn { left_ms: 0 },
            _ => Quiet::Lost,
        };
        assert!(quiet != Quiet::Lost || self.turned, "lost only once a turn arrived");
        assert!(quiet == Quiet::Fine || silent >= SILENCE_SLICE_MS, "a whole slice first");
        quiet
    }
}

/// What a connecting client does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attempt {
    Wait,
    /// Connect, or send the request again.
    Try,
    GiveUp,
}

/// The client's connection attempts.
#[derive(Clone, Copy, Debug)]
pub struct Retry {
    tries: u32,
    due_ms: Option<u64>,
    answered: bool,
}

impl Retry {
    pub fn fresh() -> Retry {
        let retry = Retry { tries: 0, due_ms: None, answered: false };
        assert_eq!(retry.tries, 0);
        assert!(retry.due_ms.is_none(), "the first attempt is at once");
        retry
    }

    pub fn poll(&mut self, now_ms: u64) -> Attempt {
        if self.answered || self.due_ms.is_some_and(|due| now_ms < due) {
            assert!(self.answered || self.tries > 0, "a wait follows an attempt");
            return Attempt::Wait;
        }
        if self.tries >= CONNECTION_TRIES_MAX {
            assert!(!self.answered, "an answered client does not give up");
            return Attempt::GiveUp;
        }
        self.tries += 1;
        let wait = if self.tries == 1 { RETRY_FIRST_MS } else { RETRY_AGAIN_MS };
        assert!(!self.answered, "an answered client does not try");
        self.due_ms = Some(now_ms + wait);
        assert!(self.tries <= CONNECTION_TRIES_MAX, "bounded attempts");
        assert!(self.due_ms.is_some_and(|due| due > now_ms), "the next attempt is later");
        Attempt::Try
    }

    /// The host answered: no more attempts until [`Retry::restart`].
    pub fn answered(&mut self) {
        assert!(self.tries > 0, "an attempt was made");
        self.answered = true;
        assert!(self.answered);
    }

    /// The connection was lost: try again from the first attempt.
    pub fn restart(&mut self) {
        *self = Retry::fresh();
        assert!(!self.answered, "waiting for an answer again");
        assert_eq!(self.tries, 0, "from the first attempt");
    }

    pub fn tries(&self) -> u32 {
        assert!(self.tries <= CONNECTION_TRIES_MAX, "bounded attempts");
        assert!(!self.answered || self.tries > 0, "an answer follows an attempt");
        self.tries
    }
}

/// The host's dropped players, each with the time it dropped.
#[derive(Clone, Copy, Debug)]
pub struct Absences {
    since_ms: [Option<u64>; PLAYER_COUNT_MAX],
}

impl Absences {
    pub fn none() -> Absences {
        let absences = Absences { since_ms: [None; PLAYER_COUNT_MAX] };
        assert_eq!(absences.absent(), 0, "nobody is away");
        assert_eq!(absences.since_ms.len(), PLAYER_COUNT_MAX);
        absences
    }

    /// `player`'s connection dropped at `now_ms`; a second drop keeps the first time.
    pub fn dropped(&mut self, player: u8, now_ms: u64) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a slot");
        let slot = &mut self.since_ms[usize::from(player)];
        if slot.is_none() {
            *slot = Some(now_ms);
        }
        assert!(slot.is_some_and(|since| since <= now_ms), "away since then");
        assert_ne!(self.absent() & (1 << player), 0, "marked away");
    }

    /// `player` is back; whether it was away.
    pub fn returned(&mut self, player: u8) -> bool {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a slot");
        let was = self.since_ms[usize::from(player)].take().is_some();
        assert!(self.since_ms[usize::from(player)].is_none(), "back");
        assert_eq!(self.absent() & (1 << player), 0, "no longer away");
        was
    }

    /// The players away for the whole window by `now_ms`, one bit each; they are forgotten.
    pub fn expired(&mut self, now_ms: u64) -> u32 {
        let away = self.absent();
        let mut mask = 0u32;
        for (player, slot) in (0u32..).zip(&mut self.since_ms) {
            if slot.is_some_and(|since| now_ms >= since + RECONNECT_WINDOW_MS) {
                *slot = None;
                mask |= 1 << player;
            }
        }
        assert_eq!(self.absent() & mask, 0, "the expired are forgotten");
        assert_eq!(mask & !away, 0, "only those away expire");
        assert_eq!(mask >> PLAYER_COUNT_MAX, 0, "only slots");
        mask
    }

    /// The players away now, one bit each.
    pub fn absent(&self) -> u32 {
        let away = (0u32..).zip(&self.since_ms).filter(|(_, since)| since.is_some());
        let mask = away.fold(0u32, |mask, (player, _)| mask | (1 << player));
        assert_eq!(mask >> PLAYER_COUNT_MAX, 0, "only slots");
        let count = self.since_ms.iter().filter(|s| s.is_some()).count();
        assert_eq!(mask.count_ones() as usize, count, "a bit for each player away");
        mask
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Silence warns from the first whole slice, is lost at the eighth (the 75 s count passed),
    /// is excused before any turn, and anything heard resets it.
    #[test]
    fn silence_is_counted_in_slices() {
        let mut silence = Silence::new(1000);
        assert_eq!(silence.poll(10_999), Quiet::Fine, "less than a slice");
        assert_eq!(silence.poll(11_000), Quiet::Warn { left_ms: 65_000 });
        assert_eq!(silence.poll(81_000), Quiet::Warn { left_ms: 0 }, "no turn yet: excused");
        silence.heard(2000, true);
        assert_eq!(silence.poll(72_000), Quiet::Warn { left_ms: 5000 }, "seven slices");
        assert_eq!(silence.poll(81_999), Quiet::Warn { left_ms: 5000 });
        assert_eq!(silence.poll(82_000), Quiet::Lost, "eight slices");
        silence.heard(82_000, false);
        assert_eq!(silence.poll(82_000), Quiet::Fine, "a heartbeat resets it");
    }

    /// The first attempt is at once, the second 10 s later, then every 5 s, and after the
    /// last the client gives up; an answer stops the attempts and a restart begins again.
    #[test]
    fn connection_attempts_back_off() {
        let mut retry = Retry::fresh();
        assert_eq!(retry.poll(0), Attempt::Try);
        assert_eq!(retry.poll(9_999), Attempt::Wait);
        assert_eq!(retry.poll(10_000), Attempt::Try);
        assert_eq!(retry.poll(14_999), Attempt::Wait);
        let mut now = 15_000;
        for _ in 2..CONNECTION_TRIES_MAX {
            assert_eq!(retry.poll(now), Attempt::Try);
            now += RETRY_AGAIN_MS;
        }
        assert_eq!(retry.poll(now), Attempt::GiveUp);
        assert_eq!(retry.tries(), CONNECTION_TRIES_MAX);
        retry.restart();
        assert_eq!(retry.poll(now), Attempt::Try, "at once after a restart");
        retry.answered();
        assert_eq!(retry.poll(now + 60_000), Attempt::Wait, "answered");
    }

    /// A dropped player is away until it returns or its 20 s window passes.
    #[test]
    fn absences_expire_after_the_window() {
        let mut absences = Absences::none();
        absences.dropped(2, 1000);
        absences.dropped(5, 3000);
        absences.dropped(2, 2000);
        assert_eq!(absences.absent(), 0b100100);
        assert_eq!(absences.expired(20_999), 0, "inside the window");
        assert_eq!(absences.expired(21_000), 0b100, "player 2's window, from its first drop");
        assert!(absences.returned(5), "back in time");
        assert!(!absences.returned(5), "already back");
        assert_eq!(absences.expired(99_000), 0, "nobody left away");
    }
}
