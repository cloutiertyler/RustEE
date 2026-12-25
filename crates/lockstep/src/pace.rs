//! The host's turn timing, as the original's server tunes it (`notes/network_messages.md` 4.2
//! and 4.3, `NESynchronousServer::SendCommunicationsTick` and `TuneForSlowNetwork`).
//!
//! A send timer fires every **interval**, 350 ms to start with. When it fires and every player
//! has answered the last turn, the host measures the slowest player's response time: an
//! interval below it is raised to it plus a margin (at most the maximum; twenty raises at the
//! maximum boot the slowest player), and otherwise the interval shrinks by a step (10 ms below
//! 500 ms, 20 ms below 1000 ms, else 100 ms) as long as it stays at or above 350 ms, unless ten
//! lag events have piled up. Then the next turn goes out. When someone has not answered, no
//! turn goes out: the host sends a heartbeat instead, resends the last turn after two such
//! periods in a row and every third period after that, grows the interval to the maximum,
//! and after ten resends boots everyone still lagging. That is the "waiting for players" stall.
//!
//! Each turn grants the ticks its interval covers (`interval / 50 ms`, from 1 to
//! [`TICKS_PER_TURN_MAX`]): the original recomputes its physics ticks per communications tick
//! from the interval and its tick rate through a formula Ghidra lost (4.3, a gap); with the
//! port's fixed 50 ms ticks this is the natural reading, so game time keeps up with wall time.
//!
//! The runtime margin and maximum are gaps too (`DAT_009194xx`, zero in the file): the port
//! takes a 50 ms margin and the longest interval its turns can cover (16 ticks, 800 ms). How
//! lag events are forgotten is not read: the port forgets them after ten answered periods in a
//! row. Pure: the caller passes the time in milliseconds.

use crate::TICKS_PER_TURN_MAX;
use game::world::PLAYER_COUNT_MAX;

/// A physics tick of game time.
pub const TICK_MS: u32 = 50;
/// The original's default send interval (`+0x19c`).
pub const INTERVAL_DEFAULT_MS: u32 = 350;
/// The longest interval one turn's ticks cover.
pub const INTERVAL_MAX_MS: u32 = TICK_MS * TICKS_PER_TURN_MAX as u32;
/// Resends of one turn before everyone still lagging is booted.
pub const RESENDS_MAX: u32 = 10;
/// Raises at the maximum interval before the slowest player is booted.
pub const RAISES_AT_MAX_LIMIT: u32 = 20;
/// Lag events that stop the interval shrinking.
pub const LAG_EVENTS_MAX: u32 = 10;
/// Answered periods in a row after which lag events are forgotten (the port's choice).
pub const CALM_PERIODS: u32 = 10;

const _: () = assert!(INTERVAL_DEFAULT_MS < INTERVAL_MAX_MS);
const _: () = assert!(INTERVAL_DEFAULT_MS / TICK_MS >= 1, "the default interval grants ticks");

/// The bounds the interval moves in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    /// The interval a game starts at, and the floor it shrinks to.
    pub interval_min_ms: u32,
    pub interval_max_ms: u32,
    /// Added to the slowest response when the interval is raised to it.
    pub margin_ms: u32,
}

impl Timing {
    /// The original's: 350 ms to start, and the port's margin and maximum.
    pub const ORIGINAL: Timing = Timing {
        interval_min_ms: INTERVAL_DEFAULT_MS,
        interval_max_ms: INTERVAL_MAX_MS,
        margin_ms: 50,
    };
    /// As fast as the players answer, one tick a turn, with nothing tuned: for headless tests.
    /// A period with someone lagging still lasts the original's 350 ms.
    pub const UNPACED: Timing = Timing { interval_min_ms: 0, interval_max_ms: 0, margin_ms: 0 };
}

/// What the host does when [`Pacer::poll`] is called.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The send timer has not fired.
    Wait,
    /// Everyone answered: send the next turn, granting `ticks`.
    Send { ticks: u8 },
    /// Someone has not answered: no turn this period, a heartbeat instead.
    Alive,
    /// Resend the last turn to these players (one bit each).
    Resend { players: u32 },
    /// Remove these players (one bit each); poll again at once.
    Boot { players: u32 },
}

/// The send timer and the interval tuning.
#[derive(Clone, Copy, Debug)]
pub struct Pacer {
    timing: Timing,
    interval_ms: u32,
    /// When the send timer fires next.
    due_ms: u64,
    /// When a player still silent makes the next lag period: a period after the turn went out,
    /// and after each lag period.
    lag_due_ms: u64,
    /// The last turn sent and when.
    sent: Option<(u32, u64)>,
    /// Each player's last response time to a turn.
    response_ms: [Option<u32>; PLAYER_COUNT_MAX],
    /// Periods in a row someone has not answered the last turn.
    waiting: u32,
    /// Resends of the last turn.
    resends: u32,
    raises_at_max: u32,
    lag_events: u32,
    calm: u32,
}

impl Pacer {
    /// A pacer whose timer fires first at `now_ms`.
    pub fn new(timing: Timing, now_ms: u64) -> Pacer {
        assert!(timing.interval_min_ms <= timing.interval_max_ms, "a range");
        assert!(timing.interval_max_ms <= INTERVAL_MAX_MS, "turns cover the interval");
        let pacer = Pacer {
            timing,
            interval_ms: timing.interval_min_ms,
            due_ms: now_ms,
            lag_due_ms: now_ms,
            sent: None,
            response_ms: [None; PLAYER_COUNT_MAX],
            waiting: 0,
            resends: 0,
            raises_at_max: 0,
            lag_events: 0,
            calm: 0,
        };
        assert_eq!(pacer.interval_ms, timing.interval_min_ms, "starts at the default");
        pacer
    }

    /// The timer: `lagging` are the players that have not answered the last turn and `present`
    /// those still in the game (one bit each).
    pub fn poll(&mut self, now_ms: u64, lagging: u32, present: u32) -> Step {
        assert_eq!(lagging & !present, 0, "only present players lag");
        if now_ms < self.due_ms {
            return Step::Wait;
        }
        if lagging != 0 {
            if now_ms < self.lag_due_ms {
                return Step::Wait;
            }
            return self.lag(now_ms, lagging);
        }
        self.waiting = 0;
        self.resends = 0;
        if let Some(slowest) = self.tune(present) {
            return Step::Boot { players: 1 << slowest };
        }
        self.advance(now_ms);
        self.lag_due_ms = now_ms + u64::from(self.lag_period_ms());
        let ticks = self.ticks();
        assert!(self.due_ms > now_ms || self.interval_ms == 0, "the timer is rearmed");
        assert!((1..=TICKS_PER_TURN_MAX).contains(&ticks), "a turn grants ticks");
        Step::Send { ticks }
    }

    /// A period when someone has not answered.
    fn lag(&mut self, now_ms: u64, lagging: u32) -> Step {
        assert_ne!(lagging, 0, "someone lags");
        assert!(now_ms >= self.lag_due_ms, "a whole period has passed");
        self.lag_events = (self.lag_events + 1).min(LAG_EVENTS_MAX);
        self.calm = 0;
        if self.resends >= RESENDS_MAX {
            self.resends = 0;
            self.waiting = 0;
            return Step::Boot { players: lagging };
        }
        self.advance(now_ms);
        self.lag_due_ms = now_ms + u64::from(self.lag_period_ms());
        self.waiting += 1;
        let resend = self.waiting >= 2 && (self.waiting - 2) % 3 == 0;
        if !resend {
            return Step::Alive;
        }
        self.resends += 1;
        if self.interval_ms + self.timing.margin_ms <= self.timing.interval_max_ms {
            self.interval_ms = self.timing.interval_max_ms;
        }
        self.lag_due_ms = now_ms + u64::from(self.lag_period_ms());
        assert!(self.resends <= RESENDS_MAX, "bounded resends");
        assert!(self.waiting >= 2, "two periods before the first resend");
        Step::Resend { players: lagging }
    }

    /// Everyone answered: follow the slowest response. Returns a player to boot.
    fn tune(&mut self, present: u32) -> Option<u8> {
        let (max, margin) = (self.timing.interval_max_ms, self.timing.margin_ms);
        let answers = (0u8..).zip(self.response_ms).filter(|(p, _)| present & (1 << p) != 0);
        let slowest = answers.filter_map(|(p, r)| r.map(|r| (r, p))).max_by_key(|(r, _)| *r);
        self.calm += 1;
        if self.calm >= CALM_PERIODS {
            self.lag_events = 0;
        }
        if max == 0 {
            // Unpaced: turns go out as fast as answers come, with nothing to tune.
            return None;
        }
        match slowest {
            Some((response, player)) if self.interval_ms < response => {
                if response.saturating_add(margin) <= max {
                    self.interval_ms = response + margin;
                } else {
                    self.interval_ms = max;
                    self.raises_at_max += 1;
                    if self.raises_at_max > RAISES_AT_MAX_LIMIT {
                        self.raises_at_max = 0;
                        return Some(player);
                    }
                }
            }
            _ if self.lag_events < LAG_EVENTS_MAX => self.shrink(),
            _ => {}
        }
        assert!(self.interval_ms <= max, "within the maximum");
        assert!(self.interval_ms >= self.timing.interval_min_ms, "within the minimum");
        None
    }

    /// One step down, never below the default.
    fn shrink(&mut self) {
        let step = match self.interval_ms {
            0..500 => 10,
            500..1000 => 20,
            _ => 100,
        };
        let before = self.interval_ms;
        if self.interval_ms >= self.timing.interval_min_ms + step {
            self.interval_ms -= step;
        }
        assert!(before - self.interval_ms <= step, "one step at most");
        assert!(self.interval_ms >= self.timing.interval_min_ms, "never below the default");
        assert!(step <= 100, "a step");
    }

    /// Rearms the timer one interval on, keeping to its schedule unless it fell behind.
    fn advance(&mut self, now_ms: u64) {
        let interval = u64::from(self.interval_ms);
        let before = self.due_ms;
        self.due_ms += interval;
        if self.due_ms <= now_ms {
            self.due_ms = now_ms + interval;
        }
        assert!(self.due_ms >= now_ms, "the timer is ahead");
        assert!(self.due_ms <= now_ms + interval, "at most an interval ahead");
        assert!(self.due_ms >= before, "the timer never runs back");
    }

    /// A period while someone lags: the interval, and never shorter than the original's default
    /// (which only an unpaced host's interval is).
    fn lag_period_ms(&self) -> u32 {
        let period = self.interval_ms.max(INTERVAL_DEFAULT_MS);
        assert!(period >= self.interval_ms, "at least the interval");
        assert!(period <= INTERVAL_MAX_MS, "at most the longest interval");
        period
    }

    /// The ticks a turn grants: the interval in ticks.
    pub fn ticks(&self) -> u8 {
        let ticks = (self.interval_ms / TICK_MS).clamp(1, u32::from(TICKS_PER_TURN_MAX));
        assert!(ticks >= 1, "a turn grants a tick");
        assert!(ticks * TICK_MS <= self.interval_ms.max(TICK_MS), "never more than it covers");
        u8::try_from(ticks).expect("at most TICKS_PER_TURN_MAX")
    }

    /// Turn `turn` went out at `now_ms`.
    pub fn sent(&mut self, turn: u32, now_ms: u64) {
        assert!(self.sent.is_none_or(|(last, _)| last < turn), "turns go out in order");
        assert!(self.sent.is_none_or(|(_, at)| at <= now_ms), "time runs forward");
        self.sent = Some((turn, now_ms));
        assert_eq!(self.sent.map(|(t, _)| t), Some(turn));
    }

    /// `player` answered `turn` at `now_ms`: its response time, if it is the last turn sent.
    pub fn answered(&mut self, player: u8, turn: u32, now_ms: u64) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a slot");
        let Some((last, at)) = self.sent else { return };
        assert!(turn <= last, "only sent turns are answered");
        if last == turn {
            let response = u32::try_from(now_ms.saturating_sub(at)).unwrap_or(u32::MAX);
            self.response_ms[usize::from(player)] = Some(response);
        }
        assert!(self.sent.is_some(), "a turn was sent");
    }

    /// `player` is no longer in the game: its responses no longer count.
    pub fn forget(&mut self, player: u8) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a slot");
        let before = self.response_ms;
        self.response_ms[usize::from(player)] = None;
        assert!(
            (0..PLAYER_COUNT_MAX)
                .all(|p| p == usize::from(player) || before[p] == self.response_ms[p])
        );
        assert!(self.response_ms[usize::from(player)].is_none(), "forgotten");
    }

    pub fn interval_ms(&self) -> u32 {
        assert!(self.interval_ms <= self.timing.interval_max_ms, "within the maximum");
        assert!(self.interval_ms >= self.timing.interval_min_ms, "within the minimum");
        self.interval_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Polls every 10 ms from `from` to `to`, answering each turn `latency` ms after it went
    /// out, and returns the steps seen and the time reached.
    fn run(pacer: &mut Pacer, (from, to): (u64, u64), latency: u64) -> [u32; 5] {
        let mut seen = [0u32; 5];
        let mut answer_at = None;
        let mut turn = pacer.sent.map_or(0, |(last, _)| last + 1);
        for now in (from..to).step_by(10) {
            if answer_at.is_some_and(|at| now >= at) {
                pacer.answered(1, turn - 1, now);
                answer_at = None;
            }
            let lagging = if answer_at.is_some() { 2 } else { 0 };
            let step = pacer.poll(now, lagging, 0b11);
            let kind = match step {
                Step::Wait => 0,
                Step::Send { .. } => {
                    pacer.sent(turn, now);
                    pacer.answered(0, turn, now);
                    turn += 1;
                    answer_at = Some(now + latency);
                    1
                }
                Step::Alive => 2,
                Step::Resend { .. } => 3,
                Step::Boot { .. } => 4,
            };
            seen[kind] += 1;
        }
        seen
    }

    /// On a fast network the interval stays at 350 ms and turns grant seven ticks; on one whose
    /// round trip is 500 ms the interval rises to 550 ms (the response plus the margin), turns
    /// grant eleven ticks, and nobody is booted.
    #[test]
    fn the_interval_follows_the_slowest_response() {
        let mut fast = Pacer::new(Timing::ORIGINAL, 0);
        let seen = run(&mut fast, (0, 10_000), 20);
        assert_eq!(fast.interval_ms(), 350, "never below the default");
        assert_eq!(fast.ticks(), 7);
        assert!(seen[1] >= 28 && seen[1] <= 29, "a turn every 350 ms: {seen:?}");
        assert_eq!(seen[4], 0, "nobody booted");
        let mut slow = Pacer::new(Timing::ORIGINAL, 0);
        let seen = run(&mut slow, (0, 20_000), 500);
        // It settles around the response plus the margin, shrinking a step below the response
        // and rising back.
        assert!((490..=550).contains(&slow.interval_ms()), "{}", slow.interval_ms());
        assert!(slow.ticks() >= 9, "turns cover the longer interval");
        assert_eq!(seen[4], 0, "nobody booted");
        assert_eq!(seen[3], 0, "an answer within two periods is never resent");
    }

    /// Once the slow player speeds up, the interval shrinks back by its steps to 350 ms.
    #[test]
    fn the_interval_shrinks_back() {
        let mut pacer = Pacer::new(Timing::ORIGINAL, 0);
        run(&mut pacer, (0, 10_000), 700);
        assert!((690..=750).contains(&pacer.interval_ms()), "{}", pacer.interval_ms());
        run(&mut pacer, (10_000, 60_000), 10);
        assert_eq!(pacer.interval_ms(), 350, "shrunk by 20 ms then 10 ms steps");
    }

    /// A player that never answers: heartbeats, resends on the second period and every third
    /// after, the interval grown to the maximum, and after ten resends it is booted.
    #[test]
    fn a_silent_player_is_resent_to_then_booted() {
        let mut pacer = Pacer::new(Timing::ORIGINAL, 0);
        assert_eq!(pacer.poll(0, 0, 0b11), Step::Send { ticks: 7 });
        pacer.sent(0, 0);
        let mut steps = [Step::Wait; 40];
        let mut now = 0;
        for step in &mut steps {
            now += u64::from(pacer.interval_ms());
            *step = pacer.poll(now, 0b10, 0b11);
            if matches!(step, Step::Boot { .. }) {
                break;
            }
        }
        assert_eq!(steps[0], Step::Alive, "one quiet period");
        assert_eq!(steps[1], Step::Resend { players: 0b10 }, "resent on the second");
        assert_eq!(pacer.interval_ms(), INTERVAL_MAX_MS, "grown to the maximum");
        assert_eq!(steps[2..4], [Step::Alive, Step::Alive]);
        assert_eq!(steps[4], Step::Resend { players: 0b10 }, "then every third");
        let resends = steps.iter().filter(|s| matches!(s, Step::Resend { .. })).count();
        assert_eq!(resends, RESENDS_MAX as usize);
        assert_eq!(steps[29], Step::Boot { players: 0b10 }, "booted after ten resends");
    }

    /// Unpaced, a turn goes out as soon as everyone answered the last, one tick each; a player
    /// that has not answered still gets a whole 350 ms period before it counts as lagging.
    #[test]
    fn unpaced_turns_follow_the_answers() {
        let mut pacer = Pacer::new(Timing::UNPACED, 0);
        assert_eq!(pacer.poll(0, 0, 0b11), Step::Send { ticks: 1 });
        pacer.sent(0, 0);
        assert_eq!(pacer.poll(1, 0b10, 0b11), Step::Wait, "not a lag period yet");
        pacer.answered(1, 0, 3);
        assert_eq!(pacer.poll(3, 0, 0b11), Step::Send { ticks: 1 }, "at once");
        pacer.sent(1, 3);
        assert_eq!(pacer.poll(353, 0b10, 0b11), Step::Alive, "a whole period silent");
        assert_eq!(pacer.poll(703, 0b10, 0b11), Step::Resend { players: 0b10 });
        assert_eq!(pacer.interval_ms(), 0, "nothing tuned");
    }

    /// A player slower than the maximum interval raises it at the maximum each period; after
    /// twenty such raises it is booted as the slowest responder.
    #[test]
    fn the_slowest_responder_is_booted() {
        let mut pacer = Pacer::new(Timing::ORIGINAL, 0);
        let mut now = 0;
        let mut booted = None;
        for turn in 0..40 {
            match pacer.poll(now, 0, 0b111) {
                Step::Send { .. } => {
                    pacer.sent(turn, now);
                    pacer.answered(1, turn, now + 900);
                    pacer.answered(2, turn, now + 100);
                }
                Step::Boot { players } => {
                    booted = Some((turn, players));
                    break;
                }
                step => panic!("{step:?}"),
            }
            now += 1000;
        }
        assert_eq!(booted, Some((21, 0b010)), "player 1, after twenty raises");
        assert_eq!(pacer.interval_ms(), INTERVAL_MAX_MS);
    }
}
