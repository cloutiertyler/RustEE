//! The person's clicks and selections, statistics 20 and 21, and their report to every peer
//! (`EEMReportStatistics`, 0xa6; `notes/players.md` 8).
//!
//! The original raises its own player's rows as the person works: row 20 for a unit-selection
//! hot key that finds units (`EEUIEHKUnitSelection::ProcessEvent` 005d8bf0, once its list of
//! matches is not empty: Tab and the comma, for one), row 21 as each selection message goes out (`FUN_00403aa1`). Every frame of the game
//! (`FUN_00546c63` → `FUN_00547365`) it reads the wall clock: the first call stamps it, a fresh
//! game draws the interval `rand() % 2500 + 2500` milliseconds from `srand(timeGetTime())`, and
//! once more than the interval has passed since the stamp it stamps again and, when either row
//! differs from what it sent last (both 0 at first), sends both to everyone (`0xff`). Every
//! peer's `Execute` (004bb713) sets the sender's rows to them.
//!
//! The port's world holds the rows only as reported, so every peer's agree; the counts live
//! here until a report carries them. The interval comes from the clock as the original's does,
//! and nothing a peer computes depends on its value.

use std::time::{Duration, Instant};

/// The interval's least and its spread (`FUN_00547365`: `rand() % 0x9c4 + 0x9c4`).
const INTERVAL_MILLISECONDS_MIN: u64 = 2500;
const INTERVAL_MILLISECONDS_SPREAD: u64 = 2500;

/// What the interface has counted and last reported.
#[derive(Debug, Default)]
pub struct Reporter {
    /// Unit-selection hot keys that found units (row 20, which the original calls clicks).
    pub clicks: u32,
    /// Selections sent (row 21).
    pub selections: u32,
    /// The last stamp and the interval, once the first frame has drawn it.
    stamp: Option<(Instant, Duration)>,
    /// The counts the last report carried.
    sent: (u32, u32),
}

impl Reporter {
    /// A unit-selection hot key that found units.
    pub fn cycled(&mut self) {
        self.clicks = self.clicks.wrapping_add(1);
        assert!(self.stamp.is_none_or(|(_, i)| i >= Duration::from_millis(2500)), "an interval");
    }

    /// A selection told to the simulation.
    pub fn selected(&mut self) {
        self.selections = self.selections.wrapping_add(1);
    }

    /// The frame's check at `now` (`FUN_00547365`): the report to send, when the interval has
    /// passed and a count changed since the last. `seed` is the clock's reading the interval is
    /// drawn from, on the first frame.
    pub fn due(&mut self, now: Instant, seed: u64) -> Option<(u32, u32)> {
        let Some((stamp, interval)) = self.stamp else {
            let spread = seed % INTERVAL_MILLISECONDS_SPREAD;
            let interval = Duration::from_millis(INTERVAL_MILLISECONDS_MIN + spread);
            self.stamp = Some((now, interval));
            assert!(interval < Duration::from_millis(5000), "under five seconds");
            return None;
        };
        if now.saturating_duration_since(stamp) <= interval {
            return None;
        }
        self.stamp = Some((now, interval));
        let counts = (self.clicks, self.selections);
        if counts == self.sent {
            return None;
        }
        self.sent = counts;
        assert_eq!(self.sent, (self.clicks, self.selections), "reported as counted");
        Some(counts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first frame only stamps the clock and draws the interval (2500 + seed % 2500 ms);
    /// nothing goes out before the interval has passed, nothing when the counts are as last
    /// sent (0 and 0 at first), and a change goes out at the next frame past the interval, which
    /// restamps the clock.
    #[test]
    fn reports_go_out_past_the_interval_when_a_count_changed() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut reporter = Reporter::default();
        assert_eq!(reporter.due(start, 2500 + 1000), None, "the first frame stamps");
        assert_eq!(reporter.due(at(3600), 0), None, "nothing counted yet");
        reporter.cycled();
        reporter.selected();
        reporter.selected();
        assert_eq!(reporter.due(at(4000), 0), None, "the stamp moved at 3600");
        assert_eq!(reporter.due(at(7101), 0), Some((1, 2)), "3501 ms after the stamp");
        assert_eq!(reporter.due(at(10_700), 0), None, "unchanged since");
        reporter.cycled();
        assert_eq!(reporter.due(at(14_301), 0), Some((2, 2)));
    }
}
