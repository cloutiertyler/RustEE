//! The mouse's unaccelerated counts on macOS, as the original gets them: DirectInput's
//! exclusive mouse reports each device's relative counts before any pointer acceleration
//! (`ISMouse::RefreshXY` 1004c7ed reads them with `GetDeviceState`, `notes/platform.md` 6.1),
//! and the system's own mouse events carry the counts after it. The HID manager
//! (`macos_hid`) reports each device's elements as they change; this module turns those
//! values into counts, with no system call, so it is tested without a window.
//!
//! A value counts when it is a relative X or Y of a generic desktop device (usage page 1,
//! usages 0x30 and 0x31); every other element is a button, a wheel or an absolute position.

/// The generic desktop usage page, and its X and Y usages.
pub(crate) const PAGE_GENERIC_DESKTOP: u32 = 0x01;
pub(crate) const USAGE_X: u32 = 0x30;
pub(crate) const USAGE_Y: u32 = 0x31;

/// A report's count, cut to this so a broken device cannot overflow the sums.
pub(crate) const REPORT_MAX: i64 = 1 << 20;

/// How many polls the system's own deltas may move the pointer with the HID manager silent
/// before the manager is taken to be refused (no permission to read the device) and the
/// deltas are used instead.
pub(crate) const SILENT_POLLS_MAX: u32 = 10;

const _: () = assert!(REPORT_MAX < 1 << 24, "a count an f32 holds exactly");
const _: () = assert!(USAGE_X != USAGE_Y);

/// An axis of the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Axis {
    X,
    Y,
}

/// The axis an element reports, if it reports a count: a relative X or Y of the generic
/// desktop page.
pub(crate) fn axis_of(page: u32, usage: u32, relative: bool) -> Option<Axis> {
    if page != PAGE_GENERIC_DESKTOP || !relative {
        return None;
    }
    let axis = match usage {
        USAGE_X => Some(Axis::X),
        USAGE_Y => Some(Axis::Y),
        _ => None,
    };
    assert!(axis.is_none() || usage == USAGE_X || usage == USAGE_Y, "only the two axes");
    axis
}

/// The counts reported since they were last taken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tally {
    x: i64,
    y: i64,
}

impl Tally {
    /// Adds one element's value (a device that reports a pair at once calls this twice).
    pub(crate) fn add(&mut self, axis: Axis, value: i64) {
        let value = value.clamp(-REPORT_MAX, REPORT_MAX);
        let before = *self;
        match axis {
            Axis::X => self.x = self.x.saturating_add(value),
            Axis::Y => self.y = self.y.saturating_add(value),
        }
        assert!(self.x.abs_diff(before.x) <= REPORT_MAX.unsigned_abs(), "one report at most");
        assert!(self.y.abs_diff(before.y) <= REPORT_MAX.unsigned_abs(), "one report at most");
    }

    /// The sums, which start again from nothing.
    pub(crate) fn take(&mut self) -> (i64, i64) {
        let taken = (self.x, self.y);
        *self = Tally::default();
        assert_eq!(*self, Tally::default(), "taken once");
        taken
    }
}

/// Which counts move the pointer: the HID manager's, as soon as it has reported any, else the
/// system's own deltas once the manager has stayed silent through motion for
/// [`SILENT_POLLS_MAX`] polls (the system allows a mouse's events, but not always reading the
/// device itself).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Source {
    reported: bool,
    silent: u32,
}

impl Source {
    /// A source with no device to wait for: the system's deltas from the first.
    pub(crate) fn refused() -> Source {
        let source = Source { reported: false, silent: SILENT_POLLS_MAX + 1 };
        assert!(source.falls_back(), "the deltas stand in");
        source
    }

    /// The counts one poll uses, from the manager's `device` counts and the system's `event`
    /// deltas of the same poll.
    pub(crate) fn choose(&mut self, device: (i64, i64), event: (i64, i64)) -> (i64, i64) {
        if device != (0, 0) {
            self.reported = true;
            self.silent = 0;
            return device;
        }
        if self.reported || event == (0, 0) {
            return (0, 0);
        }
        self.silent = self.silent.saturating_add(1);
        let chosen = if self.silent > SILENT_POLLS_MAX { event } else { (0, 0) };
        assert!(chosen == (0, 0) || self.silent > SILENT_POLLS_MAX, "after the wait");
        chosen
    }

    /// Whether the system's deltas stand in for the device.
    pub(crate) fn falls_back(&self) -> bool {
        let falls = !self.reported && self.silent > SILENT_POLLS_MAX;
        assert!(!falls || !self.reported, "a device that spoke is never replaced");
        assert!(!falls || self.silent > SILENT_POLLS_MAX, "after the wait");
        falls
    }
}

#[cfg(test)]
mod tests {
    use super::{Axis, SILENT_POLLS_MAX, Source, Tally, axis_of};

    /// Only a relative X or Y of the generic desktop page is a count: the wheel (usage 0x38),
    /// buttons (page 9), an absolute position and other pages are not.
    #[test]
    fn only_relative_x_and_y_count() {
        assert_eq!(axis_of(1, 0x30, true), Some(Axis::X));
        assert_eq!(axis_of(1, 0x31, true), Some(Axis::Y));
        assert_eq!(axis_of(1, 0x38, true), None, "the wheel");
        assert_eq!(axis_of(1, 0x30, false), None, "an absolute position");
        assert_eq!(axis_of(9, 0x30, true), None, "the button page");
        assert_eq!(axis_of(0x0d, 0x31, true), None, "a digitiser");
    }

    /// Values sum per axis, a broken value is cut, and taking empties the tally.
    #[test]
    fn values_sum_and_are_taken_once() {
        let mut tally = Tally::default();
        tally.add(Axis::X, 3);
        tally.add(Axis::X, -1);
        tally.add(Axis::Y, 5);
        assert_eq!(tally.take(), (2, 5));
        assert_eq!(tally.take(), (0, 0));
        tally.add(Axis::X, i64::MAX);
        tally.add(Axis::Y, i64::MIN);
        assert_eq!(tally.take(), (1 << 20, -(1 << 20)), "cut to a report's size");
    }

    /// The device's counts win once it has reported; the system's deltas stand in only after
    /// it stays silent through motion for [`SILENT_POLLS_MAX`] polls, and never after it spoke.
    #[test]
    fn the_device_leads_and_the_events_wait() {
        let mut source = Source::default();
        assert_eq!(source.choose((0, 0), (0, 0)), (0, 0), "no motion");
        assert_eq!(source.choose((4, -1), (6, -2)), (4, -1), "the device's");
        assert_eq!(source.choose((0, 0), (6, -2)), (0, 0), "its deltas are not added again");
        assert!(!source.falls_back());
        let mut refused = Source::default();
        for _ in 0..SILENT_POLLS_MAX {
            assert_eq!(refused.choose((0, 0), (6, -2)), (0, 0), "waiting for the device");
        }
        assert!(!refused.falls_back());
        assert_eq!(refused.choose((0, 0), (6, -2)), (6, -2), "then the system's");
        assert!(refused.falls_back());
        assert_eq!(refused.choose((0, 0), (0, 0)), (0, 0), "still no motion, none");
        let mut none = Source::refused();
        assert_eq!(none.choose((0, 0), (1, 2)), (1, 2), "no device at all");
        assert_eq!(none.choose((5, 0), (1, 2)), (5, 0), "but one that speaks leads");
        assert_eq!(none.choose((0, 0), (1, 2)), (0, 0), "and keeps the lead");
    }
}
