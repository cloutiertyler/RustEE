//! The original's pointer speed: a confined pointer moved by the mouse's own counts, as the
//! engine's mouse thread moves its pointer by DirectInput's relative counts
//! (`RTSMouse::UpdateFromDevice` 00510e5d, `notes/platform.md` 6.1).
//!
//! Each axis moves by `count × (span / pixels × sensitivity + 0.0625) × 4 / least`, in `f32` and
//! in that order: `span / pixels` is the pointer's rectangle over the screen's pixels (the
//! frame here, so 1), `sensitivity` the options' mouse sensitivity, and `least` the smallest
//! nonzero count the axis has reported since the program started, from 100 (`DAT_008a84a0`,
//! `DAT_008a84a4`, which the original logs as `MinXValue now %d`). Then the pointer is held in
//! the rectangle less one pixel (`RTSMouse::ClampPosition` 00510dad). A report with no motion on
//! either axis changes nothing, not even the clamp.

/// The smallest count each axis starts with (`DAT_008a84a0`, `DAT_008a84a4`, 100 in `.data`).
pub(crate) const LEAST_START: u32 = 100;

/// A count's size the law takes at most; the system's are far smaller, so larger ones are
/// cut to it at the edge rather than overflowing.
pub(crate) const COUNT_MAX: i64 = 1 << 20;

/// The sensitivity the law takes when none was given: the options' constructor's
/// (`FUN_0052779d` stores `0x3ea00000` at the mouse sensitivity).
pub(crate) const SENSITIVITY_DEFAULT: f32 = 0.3125;

/// The least sensitivity the options form gives the pointer (`00830adc`, 0.01).
pub(crate) const SENSITIVITY_MIN: f32 = 0.01;

/// The law's constants (`0082c4f0` and `00825988` in `Empire Earth.exe`).
const OFFSET: f32 = 0.0625;
const SCALE: f32 = 4.0;

const _: () = assert!(LEAST_START > 0, "a least count divides");
const _: () = assert!(COUNT_MAX < 1 << 24, "a count an f32 holds exactly");

/// The pointer law's state: each axis's least count, and the sensitivity it applies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Counts {
    least: (u32, u32),
    sensitivity: f32,
    /// The pointer held where it is while the grab scroll's button is down (`RTSMouse`'s
    /// `+0xa4`, which `UpdateFromDevice` 00510e5d tests before it reads a count).
    frozen: bool,
    /// The counts reported since the app last took them: `EEUIEGrabScroll::ProcessEvent`
    /// 005c8f00 reads the mouse's own counts, not the pointer.
    taken: (i64, i64),
    /// Whether any count has come since the pointer was last confined.
    live: bool,
}

impl Default for Counts {
    fn default() -> Counts {
        let made = Counts {
            least: (LEAST_START, LEAST_START),
            sensitivity: SENSITIVITY_DEFAULT,
            frozen: false,
            taken: (0, 0),
            live: false,
        };
        assert!(made.least.0 > 0 && made.least.1 > 0, "least counts divide");
        assert!(made.sensitivity >= SENSITIVITY_MIN, "a sensitivity the form allows");
        made
    }
}

impl Counts {
    /// Takes the options' mouse sensitivity, held at the form's least (as `FUN_005c76a2` holds
    /// it before storing it at the pointer's `+0x88`); a value that is not a number is ignored.
    pub(crate) fn set_sensitivity(&mut self, sensitivity: f32) {
        if sensitivity.is_finite() {
            self.sensitivity = sensitivity.clamp(SENSITIVITY_MIN, 1.0e3);
        }
        assert!(self.sensitivity >= SENSITIVITY_MIN, "at least the form's least");
        assert!(self.sensitivity.is_finite(), "a number");
    }

    /// A mouse report: its counts are kept for [`Counts::take`], and the pointer at `at` moves
    /// by them through [`Counts::step`], unless the pointer is frozen, which leaves it where
    /// it is and the least counts as they were (the whole of 00510e5d's body is skipped).
    pub(crate) fn report(
        &mut self,
        at: (f64, f64),
        counts: (i64, i64),
        frame: (u32, u32),
    ) -> (f64, f64) {
        let cut = |count: i64| count.clamp(-COUNT_MAX, COUNT_MAX);
        let counts = (cut(counts.0), cut(counts.1));
        let before = self.taken;
        self.taken = (before.0.saturating_add(counts.0), before.1.saturating_add(counts.1));
        self.live |= counts != (0, 0);
        let found = if self.frozen { at } else { self.step(at, counts, frame) };
        assert!(!self.frozen || found == at, "a frozen pointer stays");
        assert!(self.taken.0.abs_diff(before.0) <= COUNT_MAX.unsigned_abs(), "a bounded report");
        found
    }

    /// Holds the pointer where it is, or lets it move again.
    pub(crate) fn set_frozen(&mut self, frozen: bool) {
        let before = self.taken;
        self.frozen = frozen;
        assert_eq!(self.frozen, frozen, "as asked");
        assert_eq!(self.taken, before, "freezing keeps the counts");
    }

    /// The counts reported since the last call, none until a count has come: a device that
    /// reports positions only (a remote desktop) has none to give.
    pub(crate) fn take(&mut self) -> Option<(i64, i64)> {
        let taken = core::mem::take(&mut self.taken);
        assert_eq!(self.taken, (0, 0), "taken once");
        assert!(taken.0.abs() < 1 << 62 && taken.1.abs() < 1 << 62, "sums that did not wrap");
        self.live.then_some(taken)
    }

    /// Forgets the counts and the freeze as the pointer is confined afresh.
    pub(crate) fn restart(&mut self) {
        (self.taken, self.live, self.frozen) = ((0, 0), false, false);
        assert!(!self.live && !self.frozen, "a fresh start");
    }

    /// The least count each axis has reported.
    #[cfg(test)]
    pub(crate) fn least(&self) -> (u32, u32) {
        self.least
    }

    /// Where a pointer at `at` (frame pixels) goes for the mouse's `counts`, in a frame of
    /// `frame` pixels: the original's law, then its clamp. No motion leaves it where it is.
    pub(crate) fn step(
        &mut self,
        at: (f64, f64),
        counts: (i64, i64),
        frame: (u32, u32),
    ) -> (f64, f64) {
        assert!(frame.0 > 0 && frame.1 > 0, "a frame with pixels");
        let cut = |count: i64| count.clamp(-COUNT_MAX, COUNT_MAX);
        let counts = (cut(counts.0), cut(counts.1));
        if counts == (0, 0) {
            return at;
        }
        #[allow(clippy::cast_precision_loss, reason = "a frame's side, under 2^24")]
        let pixels = (frame.0 as f32, frame.1 as f32);
        // The rectangle is the frame: left and top 0, right and bottom its width and height.
        let span = pixels;
        let scale = (span.0 / pixels.0 * self.sensitivity, span.1 / pixels.1 * self.sensitivity);
        let moved = (
            axis(counts.0, &mut self.least.0, scale.0),
            axis(counts.1, &mut self.least.1, scale.1),
        );
        #[allow(clippy::cast_possible_truncation, reason = "the original's pointer is f32")]
        let start = (at.0 as f32, at.1 as f32);
        let found = (clamp(moved.0 + start.0, span.0), clamp(moved.1 + start.1, span.1));
        assert!(self.least.0 > 0 && self.least.1 > 0, "least counts stay nonzero");
        assert!((0.0..span.0).contains(&found.0) && (0.0..span.1).contains(&found.1), "held");
        (f64::from(found.0), f64::from(found.1))
    }
}

/// One axis's motion for `count`, lowering the axis's `least` first when the count is
/// smaller; nothing for no count.
fn axis(count: i64, least: &mut u32, scale: f32) -> f32 {
    if count == 0 {
        return 0.0;
    }
    let size = u32::try_from(count.unsigned_abs()).unwrap_or(u32::MAX);
    if size < *least {
        *least = size;
    }
    assert!(*least > 0, "a nonzero count was seen");
    #[allow(clippy::cast_precision_loss, reason = "counts are cut under 2^24")]
    let (count, least) = (count as f32, *least as f32);
    let moved = count * (scale + OFFSET) * SCALE / least;
    assert!(moved.is_finite(), "a finite step");
    moved
}

/// `RTSMouse::ClampPosition` on one axis whose rectangle runs from 0 to `high`: below the
/// start is the start, at or past the end is the end less one pixel.
fn clamp(value: f32, high: f32) -> f32 {
    assert!(high >= 1.0, "a side of a pixel at least");
    let held = if value.is_nan() || value < 0.0 {
        0.0
    } else if value < high {
        value
    } else {
        high - 1.0
    };
    assert!((0.0..high).contains(&held), "inside the rectangle");
    held
}

#[cfg(test)]
mod tests {
    use super::Counts;

    /// The law at the default sensitivity, worked by hand from 00510e5d: the first count of 5
    /// makes 5 the least, so it moves `5 × (0.3125 + 0.0625) × 4 / 5` = 1.5 pixels; a later
    /// count of 2 lowers the least to 2 and moves 1.5 again; then 6 moves 6 × 1.5 / 2 = 4.5.
    #[test]
    fn the_original_law_divides_by_the_least_count() {
        let mut counts = Counts::default();
        let frame = (800, 600);
        assert_eq!(counts.step((100.0, 100.0), (5, 0), frame), (101.5, 100.0));
        assert_eq!(counts.least(), (5, 100), "the y axis has seen nothing");
        assert_eq!(counts.step((101.5, 100.0), (-2, 0), frame), (100.0, 100.0));
        assert_eq!(counts.step((100.0, 100.0), (6, 0), frame), (104.5, 100.0));
        assert_eq!(counts.least(), (2, 100));
        // Once a single count has been seen, each count is 1.5 pixels at this sensitivity.
        assert_eq!(counts.step((100.0, 100.0), (0, 1), frame), (100.0, 101.5));
        assert_eq!(counts.step((100.0, 101.5), (0, 4), frame), (100.0, 107.5));
    }

    /// The sensitivity scales the term before the 0.0625; the form's least holds; the clamp
    /// keeps the pointer on the frame, the far edges one pixel in, and no motion is no change.
    #[test]
    fn sensitivity_and_the_clamp() {
        let mut counts = Counts::default();
        counts.set_sensitivity(1.0);
        let frame = (800, 600);
        assert_eq!(counts.step((10.0, 10.0), (1, 1), frame), (14.25, 14.25), "(1 + 1/16) × 4");
        counts.set_sensitivity(0.0);
        let least = f64::from((0.01f32 + 0.0625) * 4.0 + 10.0);
        assert_eq!(counts.step((10.0, 10.0), (1, 0), frame), (least, 10.0), "(0.01 + 1/16) × 4");
        assert!((least - 10.29).abs() < 1.0e-5, "about 0.29 a count");
        counts.set_sensitivity(f32::NAN);
        assert_eq!(counts.step((10.0, 10.0), (1, 0), frame), (least, 10.0), "kept");
        assert_eq!(counts.step((5.0, 5.0), (-100, -100), frame), (0.0, 0.0), "the start");
        assert_eq!(counts.step((799.5, 5.0), (10_000, 0), frame), (799.0, 5.0), "less one");
        assert_eq!(counts.step((799.5, 599.7), (0, 0), frame), (799.5, 599.7), "untouched");
        assert_eq!(counts.step((1.0, 1.0), (i64::MAX, 0), frame), (799.0, 1.0), "cut");
    }

    /// The grab scroll's button freezes the pointer while the counts still come: the pointer
    /// stays and the least counts are not lowered, as 00510e5d skips its body; the counts are
    /// taken once, summed since the last call; and none come before the first count.
    #[test]
    fn a_frozen_pointer_stays_while_its_counts_are_taken() {
        let mut counts = Counts::default();
        let frame = (800, 600);
        assert_eq!(counts.take(), None, "no count yet");
        assert_eq!(counts.report((100.0, 100.0), (0, 0), frame), (100.0, 100.0));
        assert_eq!(counts.take(), None, "no motion is no count");
        counts.set_frozen(true);
        assert_eq!(counts.report((100.0, 100.0), (3, -2), frame), (100.0, 100.0), "held");
        assert_eq!(counts.report((100.0, 100.0), (4, 1), frame), (100.0, 100.0), "held");
        assert_eq!(counts.least(), (100, 100), "the least counts wait");
        assert_eq!(counts.take(), Some((7, -1)), "summed");
        assert_eq!(counts.take(), Some((0, 0)), "taken once");
        counts.set_frozen(false);
        assert_eq!(counts.report((100.0, 100.0), (2, 0), frame), (101.5, 100.0));
        assert_eq!(counts.least(), (2, 100), "and lower again");
        counts.restart();
        assert_eq!(counts.take(), None, "forgotten");
    }
}
