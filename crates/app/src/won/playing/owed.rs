//! What the network has granted and the world has not run yet, and when it runs: the original's
//! client answers a communications tick as it comes, while its physics thread takes them from a
//! queue and runs the physics ticks they grant by a timer of the tick's rate (`RTSPhysics::Main`
//! 005532fb, `EEPhysics::Update` 00546c63; `notes/world.md` 6.1). So a tick that grants seven is
//! played over 350 ms, and one that grants forty-five while somebody lags over 2,250.

use crate::sim::{TICKS_PER_FRAME_MAX, TICKS_PER_WAKE};
use std::collections::VecDeque;

/// Communications ticks waiting past which they are run at once, however long that takes
/// **[port]**: a machine that cannot keep up then answers late, which holds the host back, as
/// the port's host does not tune the rate to the slowest machine.
const WAITING_MAX: usize = 3;
/// The physics ticks a second before any communications tick said another.
const RATE_FIRST: u8 = 20;

/// A communications tick as it came, kept until the ticks before it are run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Held {
    pub number: u32,
    pub rate: u8,
    pub grant: u8,
    pub checksum: bool,
    pub dump: bool,
    pub count: u8,
    pub inputs: Vec<u8>,
    /// The players it removes: the world player, whether out of sync, whether leaving anyway.
    pub removed: Vec<(u8, bool, bool)>,
}

impl Held {
    /// The tick as the executor runs it.
    pub fn turn(&self) -> lockstep::original_feed::Turn<'_> {
        assert!(self.rate > 0, "a rate");
        assert!(self.count > 0 || self.inputs.is_empty(), "inputs or none");
        lockstep::original_feed::Turn {
            rate: self.rate,
            grant: self.grant,
            checksum: self.checksum,
            dump: self.dump,
            count: self.count,
            inputs: &self.inputs,
        }
    }
}

/// What the game runs in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// A save request on its own between two ticks.
    Save(Vec<u8>),
    Turn(Held),
}

/// What to do now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Next {
    /// One of the physics ticks the last turn granted.
    Tick,
    Step(Step),
}

/// The steps waiting, and the timer.
#[derive(Debug)]
pub(super) struct Owed {
    waiting: VecDeque<Step>,
    /// Physics ticks the last turn taken still grants (`EEPhysics` `+0xb8`).
    left: u8,
    rate: u8,
    /// When the timer last ran out, in the session's milliseconds.
    woke_ms: Option<u64>,
    /// Physics ticks this frame may still run, and whether it ran one.
    due: u32,
    ran: bool,
}

impl Default for Owed {
    fn default() -> Owed {
        const _: () = assert!(RATE_FIRST > 0, "the timer's divisor");
        const _: () = assert!(TICKS_PER_FRAME_MAX >= TICKS_PER_WAKE, "a frame holds a wake");
        const _: () = assert!(WAITING_MAX > 1, "two turns waiting only double the pace");
        Owed {
            waiting: VecDeque::new(),
            left: 0,
            rate: RATE_FIRST,
            woke_ms: None,
            due: 0,
            ran: false,
        }
    }
}

impl Owed {
    pub fn push(&mut self, step: Step) {
        self.waiting.push_back(step);
        assert!(!self.waiting.is_empty(), "kept");
        assert!(self.waiting.len() < 1 << 16, "a host waits for each answer");
    }

    /// Whether everything granted has been run.
    pub fn is_empty(&self) -> bool {
        self.left == 0 && self.waiting.is_empty()
    }

    pub fn turns(&self) -> usize {
        self.waiting.iter().filter(|s| matches!(s, Step::Turn(_))).count()
    }

    /// A frame at `now_ms`: each time the timer (`floor(1000 / rate)` ms) ran out since the last
    /// frame allows one physics tick, or two while more than one communications tick waits.
    pub fn wake(&mut self, now_ms: u64) {
        assert!(self.rate > 0, "a rate");
        let interval = u64::from((1000 / u32::from(self.rate)).max(1));
        let woke = self.woke_ms.unwrap_or(now_ms).min(now_ms);
        let wakes = (now_ms - woke) / interval;
        self.woke_ms = Some(woke + wakes * interval);
        let each = if self.turns() > 1 { TICKS_PER_WAKE } else { 1 };
        let most = u64::from(TICKS_PER_FRAME_MAX);
        self.due = u32::try_from(wakes.min(most)).expect("a few") * each;
        (self.due, self.ran) = (self.due.min(TICKS_PER_FRAME_MAX), false);
        assert!(self.due <= TICKS_PER_FRAME_MAX, "a frame's most");
        assert!(self.woke_ms.is_some_and(|woke| now_ms - woke < interval), "the timer runs");
    }

    /// The next thing to run this frame, if any; with `all`, whatever the timer says. A turn is
    /// opened only with its first physics tick to follow at once, as one update of the original
    /// does both, and what grants none begins a frame of its own: so between two frames the
    /// world is as a tick left it, the same on every peer at the same tick.
    pub fn next(&mut self, all: bool) -> Option<Next> {
        let behind = all || self.turns() > WAITING_MAX;
        if self.left == 0 {
            let grant = match self.waiting.front()? {
                Step::Turn(held) => held.grant,
                Step::Save(_) => 0,
            };
            if behind {
                self.due = self.due.max(u32::from(grant));
                assert!(self.due >= u32::from(grant), "all it grants");
            }
            if (grant > 0 && self.due == 0) || (grant == 0 && self.ran) {
                return None;
            }
            let step = self.waiting.pop_front()?;
            if let Step::Turn(held) = &step {
                (self.left, self.rate) = (held.grant, held.rate.max(1));
            }
            assert!(self.rate > 0, "a rate");
            assert!(self.left == grant, "its ticks follow");
            assert!(self.left == 0 || self.due > 0, "the first at once");
            return Some(Next::Step(step));
        }
        if behind {
            self.due = self.due.max(u32::from(self.left));
        }
        if self.due == 0 {
            return None;
        }
        (self.due, self.left, self.ran) = (self.due - 1, self.left - 1, true);
        Some(Next::Tick)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(number: u32, grant: u8) -> Step {
        Step::Turn(Held {
            number,
            rate: 20,
            grant,
            checksum: false,
            dump: false,
            count: 0,
            inputs: Vec::new(),
            removed: Vec::new(),
        })
    }

    /// What a frame at `now` runs: the physics ticks and the turns opened.
    fn frame(owed: &mut Owed, now: u64) -> (u32, u32) {
        owed.wake(now);
        let (mut ticks, mut turns) = (0, 0);
        while let Some(next) = owed.next(false) {
            match next {
                Next::Tick => ticks += 1,
                Next::Step(_) => turns += 1,
            }
        }
        (ticks, turns)
    }

    /// A grant of forty-five is played a tick each 50 ms, never several in a frame of a 60th.
    #[test]
    fn a_long_grant_is_played_at_its_rate() {
        let mut owed = Owed::default();
        assert_eq!(frame(&mut owed, 0), (0, 0));
        owed.push(turn(1, 45));
        let mut played = 0;
        for now in (16..2300).step_by(16) {
            let (ticks, _) = frame(&mut owed, now);
            assert!(ticks <= 1, "smoothly");
            played += ticks;
            assert!(u64::from(played) * 50 <= now, "no faster than its rate");
        }
        assert_eq!(played, 45);
        assert!(owed.is_empty());
    }

    /// With two turns waiting it runs twice as fast, a late frame at most a few ticks, and a
    /// backlog past the most at once.
    #[test]
    fn a_game_behind_catches_up() {
        let mut owed = Owed::default();
        frame(&mut owed, 0);
        for number in 0..3 {
            owed.push(turn(number, 7));
        }
        assert_eq!(frame(&mut owed, 40), (0, 0), "the timer has not run out");
        assert_eq!(frame(&mut owed, 50), (2, 1), "two a wake");
        assert_eq!(frame(&mut owed, 10_000), (TICKS_PER_FRAME_MAX, 0), "a frame's most");
        for number in 3..8 {
            owed.push(turn(number, 7));
        }
        let (ticks, _) = frame(&mut owed, 10_010);
        assert!(ticks >= 7 * 3, "past the most waiting, at once: {ticks}");
        assert!(owed.turns() <= WAITING_MAX);
    }

    /// Everything goes in order, and all of it when asked, what grants nothing in a frame of
    /// its own.
    #[test]
    fn all_that_is_owed_runs_in_order_when_asked() {
        let mut owed = Owed::default();
        owed.push(turn(1, 2));
        owed.push(Step::Save(vec![1]));
        owed.push(turn(2, 0));
        let mut seen = Vec::new();
        for now in 0..3 {
            owed.wake(now);
            while let Some(next) = owed.next(true) {
                seen.push((now, next));
            }
        }
        let step = Next::Step;
        assert_eq!(
            seen,
            [
                (0, step(turn(1, 2))),
                (0, Next::Tick),
                (0, Next::Tick),
                (1, step(Step::Save(vec![1]))),
                (1, step(turn(2, 0)))
            ]
        );
        assert!(owed.is_empty());
    }
}
