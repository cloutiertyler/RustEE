//! Watches a sound output that has stopped taking samples: headphones pulled out, a screen with
//! speakers unplugged, the machine back from sleep. The system usually moves the output to the
//! new device by itself; when it does not, the output is opened again.

/// How long an output may take nothing before it counts as stopped: far past its buffers
/// (70 ms) and a change of device the system makes itself.
const STOPPED_NANOSECONDS: u64 = 1_000_000_000;
/// The longest wait between two tries at opening it again.
const RETRY_NANOSECONDS_MAX: u64 = 8_000_000_000;
/// How long to wait after the system says a device changed: long enough for an output that the
/// system moved by itself to take its next buffer (23 ms each), short enough not to be heard
/// as a gap more than a moment.
const HASTENED_NANOSECONDS: u64 = 200_000_000;
const _: () = assert!(STOPPED_NANOSECONDS < RETRY_NANOSECONDS_MAX, "the waits grow");
const _: () = assert!(HASTENED_NANOSECONDS < STOPPED_NANOSECONDS, "sooner");

/// How many buffers the output had taken when last seen to move, when that was, and how long to
/// wait from then.
#[derive(Debug)]
pub(crate) struct Watch {
    taken: u64,
    moved_at: u64,
    wait: u64,
}

impl Watch {
    /// A watch started at `now` (nanoseconds of a monotonic clock).
    pub(crate) fn new(now: u64) -> Watch {
        Watch { taken: 0, moved_at: now, wait: STOPPED_NANOSECONDS }
    }

    /// Whether to open the output again: it has taken no buffer past `taken` for the wait, which
    /// doubles with each try that does not help and starts over once buffers move.
    pub(crate) fn stopped(&mut self, taken: u64, now: u64) -> bool {
        assert!(now >= self.moved_at, "the clock is monotonic");
        if taken != self.taken {
            *self = Watch { taken, moved_at: now, wait: STOPPED_NANOSECONDS };
            return false;
        }
        let stopped = now - self.moved_at >= self.wait;
        if stopped {
            self.moved_at = now;
            self.wait = (self.wait * 2).min(RETRY_NANOSECONDS_MAX);
        }
        assert!(self.wait >= HASTENED_NANOSECONDS, "never hasty");
        stopped
    }

    /// The system said a device changed at `now`: an output that has not taken a buffer a
    /// fifth of a second from then counts as stopped. One that goes on taking them is left
    /// alone, as the system moved it.
    pub(crate) fn hasten(&mut self, now: u64) {
        assert!(now >= self.moved_at, "the clock is monotonic");
        self.moved_at = now;
        self.wait = HASTENED_NANOSECONDS;
        assert!(self.wait < STOPPED_NANOSECONDS, "sooner than without the word");
    }
}

#[cfg(test)]
mod tests {
    use super::Watch;

    /// An output that takes buffers is left alone; one that stops is opened again after a second,
    /// then after two, four and at most eight more; moving again starts over.
    #[test]
    fn a_stopped_output_is_tried_again_ever_more_rarely() {
        const SECOND: u64 = 1_000_000_000;
        let mut watch = Watch::new(0);
        for tenth in 1..=50 {
            assert!(!watch.stopped(tenth, tenth * SECOND / 10), "it plays");
        }
        let tries: Vec<u64> =
            (51..=400).filter(|tenth| watch.stopped(50, tenth * SECOND / 10)).collect();
        assert_eq!(tries, [60, 80, 120, 200, 280, 360], "1, 2, 4, 8, 8 and 8 seconds");
        assert!(!watch.stopped(51, 41 * SECOND), "it plays again");
        assert!(!watch.stopped(51, 41 * SECOND + SECOND / 2));
        assert!(watch.stopped(51, 42 * SECOND), "a second, as at first");
    }

    /// After the system's word, an output that takes nothing for a fifth of a second is opened
    /// again, then ever more rarely as before; one that takes a buffer is left alone.
    #[test]
    fn a_word_from_the_system_looks_sooner() {
        const MILLISECOND: u64 = 1_000_000;
        let mut watch = Watch::new(0);
        assert!(!watch.stopped(3, 100 * MILLISECOND), "it plays");
        watch.hasten(150 * MILLISECOND);
        assert!(!watch.stopped(3, 300 * MILLISECOND));
        assert!(watch.stopped(3, 350 * MILLISECOND), "a fifth of a second after the word");
        assert!(!watch.stopped(3, 700 * MILLISECOND), "then not at once again");
        assert!(watch.stopped(3, 750 * MILLISECOND), "but sooner than a second");
        let mut moved = Watch::new(0);
        moved.hasten(10 * MILLISECOND);
        assert!(!moved.stopped(4, 100 * MILLISECOND), "the system moved it");
        assert!(!moved.stopped(4, 300 * MILLISECOND), "and the wait is a second again");
    }
}
