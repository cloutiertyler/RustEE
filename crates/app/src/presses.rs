//! The original's mouse and key timing rules, as its engine's input devices apply them
//! (`notes/platform.md` 6.1): double presses, the lasso's drag threshold, and the edge scroll's
//! 25 ms poll.
//!
//! - **Double presses.** The game starts the input system with a double-press time of 250 ms
//!   (`ISInitialize` 1004a60f, called with 0xfa from the game's start-up, `named` part-028).
//!   A mouse button's press is a double press when it comes less than that after the last press
//!   that was not one (`ISMouseButton::CheckForDoublePress` 1004c97f); a key's window is 200 ms
//!   longer, 450 ms (`ISKey::CheckForDoublePress` 1004aa8f). A double press forgets the press
//!   before it, so a third quick press starts again.
//! - **Drags.** The selection lasso becomes a drag once the cursor is 10 pixels or more from
//!   where its button went down, measured straight (`GE2DPoint::DistanceTo`), and stays one
//!   until the release, wherever the cursor goes back to (`EEUICSelectUnits` slot 16, the mouse
//!   move at 0064378e: the flag `+0xd0`, the constant at 00825ad0).
//! - **The edge scroll's poll.** With the cursor on an edge the scroll steps at once, then once
//!   in each update in which a 25 ms interval has passed since the poll's start; the start moves
//!   on by the whole intervals passed, and an update that passes several still steps once
//!   (`EEAScroll::SetEdgeScrollDirections_004051a0`, `TMPoll::Poll` 1005e9a3; the step itself is
//!   `EEAScroll::Execute` 004050fc, which moves by one step whatever the count). Off the edges
//!   the poll stops, so coming back steps at once again.

/// The double-press time the game gives the input system, in milliseconds.
pub const BUTTON_DOUBLE_MILLISECONDS: u32 = 250;
/// A key's double-press window: the same time and 200 ms more.
pub const KEY_DOUBLE_MILLISECONDS: u32 = BUTTON_DOUBLE_MILLISECONDS + 200;
/// How far the cursor goes from the press before a lasso drags, in pixels.
pub const DRAG_PIXELS: f32 = 10.0;
/// The edge scroll's poll interval (`EEAScroll`'s constructor 0040509d, `TMPoll(0x19)`).
pub const EDGE_POLL_MILLISECONDS: u32 = view::steering::EDGE_POLL_MILLISECONDS;

const _: () = assert!(KEY_DOUBLE_MILLISECONDS == 450, "the key's window is longer");
const _: () = assert!(DRAG_PIXELS > 0.0, "a drag moves");
const _: () = assert!(EDGE_POLL_MILLISECONDS == 25, "the poll the original makes");

/// Whether the cursor at `to` is far enough from the press at `from` for the lasso to drag.
pub fn dragged(from: (i32, i32), to: (i32, i32)) -> bool {
    let dx = f64::from(to.0) - f64::from(from.0);
    let dy = f64::from(to.1) - f64::from(from.1);
    #[allow(clippy::cast_possible_truncation, reason = "the engine measures in single floats")]
    let distance = (dx * dx + dy * dy).sqrt() as f32;
    let far = distance >= DRAG_PIXELS;
    assert!(distance >= 0.0, "a distance");
    assert!(!far || from != to, "a drag moves the cursor");
    far
}

/// The edge scroll's poll: when it started (milliseconds), while the cursor is on an edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EdgePoll {
    started: Option<u32>,
}

impl EdgePoll {
    /// One update with the cursor on an edge (`on_edge`) or not at `now` milliseconds: whether
    /// the edge scroll steps in it.
    pub fn update(&mut self, on_edge: bool, now: u32) -> bool {
        if !on_edge {
            self.started = None;
            return false;
        }
        let Some(start) = self.started else {
            self.started = Some(now);
            return true;
        };
        let passed = now.wrapping_sub(start) / EDGE_POLL_MILLISECONDS;
        if passed > 0 {
            self.started = Some(start.wrapping_add(passed * EDGE_POLL_MILLISECONDS));
        }
        let moved = self.started.map_or(0, |s| s.wrapping_sub(start));
        assert!(moved % EDGE_POLL_MILLISECONDS == 0, "the start moves by whole intervals");
        assert!(now.wrapping_sub(self.started.unwrap_or(now)) < EDGE_POLL_MILLISECONDS);
        passed > 0
    }
}

#[cfg(test)]
mod tests {
    use super::EdgePoll;

    /// The lasso drags from 10 pixels straight, so 8 across and 6 down (10) drags where 7 and 7
    /// (9.9) does not (the mouse move at 0064378e).
    #[test]
    fn drags_start_at_ten_pixels() {
        assert!(super::dragged((100, 100), (108, 106)));
        assert!(!super::dragged((100, 100), (107, 107)));
        assert!(super::dragged((100, 100), (90, 100)), "back and left");
        assert!(!super::dragged((5, 5), (5, 5)), "no move");
    }

    /// On the edge the scroll steps at once, then in each update that passes a 25 ms interval:
    /// 40 a second at 60 frames a second, every frame at 30, and once per update whatever the
    /// gap; leaving the edge stops the poll (`EEAScroll::SetEdgeScrollDirections_004051a0`).
    #[test]
    fn the_edge_steps_every_25_milliseconds_at_most_once_an_update() {
        let mut poll = EdgePoll::default();
        assert!(poll.update(true, 1_000), "at once");
        assert!(!poll.update(true, 1_016), "16 ms");
        assert!(poll.update(true, 1_033), "past 25");
        assert!(poll.update(true, 1_050), "past 50, the start moved to 25");
        assert!(!poll.update(true, 1_066));
        assert!(poll.update(true, 1_190), "a long gap steps once");
        assert!(!poll.update(true, 1_199), "the start moved on by whole intervals, to 1_175");
        assert!(poll.update(true, 1_200), "so 1_200 is the next interval");
        assert!(!poll.update(true, 1_224), "and 1_225 the one after");
        assert!(!poll.update(false, 1_300), "off the edge");
        assert!(poll.update(true, 1_301), "back on, at once");
        let mut sixty = EdgePoll::default();
        let steps = (0..60u32).filter(|frame| sixty.update(true, frame * 1000 / 60)).count();
        assert_eq!(steps, 40, "40 steps in a second of 60 frames");
    }

    /// The input system's windows (`ISInitialize` 1004a60f called with 0xfa): a button's 250 ms
    /// and a key's 450 ms, and the drag distance 10 and the poll 25 ms, as the notes read them.
    #[test]
    fn the_windows_are_the_originals() {
        assert_eq!(super::BUTTON_DOUBLE_MILLISECONDS, 250);
        assert_eq!(super::KEY_DOUBLE_MILLISECONDS, 450);
        assert_eq!(super::DRAG_PIXELS, 10.0);
        assert_eq!(super::EDGE_POLL_MILLISECONDS, 25);
    }

    /// `GE2DPoint::DistanceTo` is straight: 10 along either axis drags, 9 does not, and the
    /// direction does not matter; the largest coordinates measure without overflow.
    #[test]
    fn drags_are_measured_straight_and_both_ways() {
        assert!(super::dragged((0, 0), (10, 0)));
        assert!(super::dragged((0, 0), (0, -10)));
        assert!(!super::dragged((0, 0), (9, 0)));
        assert!(!super::dragged((0, 0), (6, 7)), "9.2 across the slant");
        assert_eq!(super::dragged((3, 4), (-5, 10)), super::dragged((-5, 10), (3, 4)));
        assert!(super::dragged((i32::MIN, 0), (i32::MAX, 0)));
    }

    /// Exactly one interval after the start steps, one millisecond short does not; the clock
    /// wrapping past `u32::MAX` keeps the whole intervals.
    #[test]
    fn the_edge_poll_steps_at_exactly_25_and_survives_the_clock_wrapping() {
        let mut poll = EdgePoll::default();
        assert!(poll.update(true, 500));
        assert!(!poll.update(true, 524), "24 ms");
        assert!(poll.update(true, 525), "25 ms");
        let mut late = EdgePoll::default();
        let start = u32::MAX - 10;
        assert!(late.update(true, start), "at once");
        assert!(!late.update(true, start.wrapping_add(24)));
        assert!(late.update(true, start.wrapping_add(25)), "across the wrap");
        assert!(!late.update(true, start.wrapping_add(26)));
    }

    /// Off the edge nothing steps, however often it is asked, and the first update back on the
    /// edge steps at once again.
    #[test]
    fn leaving_the_edge_resets_the_poll() {
        let mut poll = EdgePoll::default();
        assert!(!poll.update(false, 0), "never on the edge");
        assert!(poll.update(true, 10));
        assert!(!poll.update(false, 11));
        assert!(!poll.update(false, 1_000));
        assert!(poll.update(true, 1_001));
        assert!(!poll.update(true, 1_002), "a step needs the interval again");
    }
}
