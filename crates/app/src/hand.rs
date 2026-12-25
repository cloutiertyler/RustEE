//! What the mouse's wheel and middle button did over a frame, for steering the camera
//! (`notes/rendering.md` 9.5): wheel notches for `view::steering::zoom_by_wheel`, and the
//! cursor's travel while the middle button is held, for the grab scroll.

use platform::{Button, Event};

/// A mouse wheel reports a line a notch (`scrollingDeltaY` of 1), so a notch is a thousand
/// thousandths.
pub const LINE_THOUSANDTHS_PER_NOTCH: i32 = 1000;
/// A trackpad reports points instead; this many make a notch **[guess: chosen so that a short
/// two-finger swipe of a few hundred points zooms a handful of notches]**.
pub const PRECISE_THOUSANDTHS_PER_NOTCH: i32 = 40_000;
/// The most notches a frame turns: twenty notches of 0.05 cross the whole zoom range, so more
/// change nothing.
pub const NOTCHES_MAX: i32 = 20;

const _: () = assert!(LINE_THOUSANDTHS_PER_NOTCH > 0, "a notch has a size");
const _: () = assert!(PRECISE_THOUSANDTHS_PER_NOTCH > LINE_THOUSANDTHS_PER_NOTCH, "points");
const _: () = assert!(NOTCHES_MAX > 0 && NOTCHES_MAX <= 1000, "steering takes up to 1000");

/// The whole notches in `carried + delta` thousandths, positive away from the person, and the
/// part of a notch left over to carry to the next event. A turn past [`NOTCHES_MAX`] counts as
/// that many and carries nothing.
pub fn wheel_notches(carried: i32, delta: i32, precise: bool) -> (i32, i32) {
    let per = if precise { PRECISE_THOUSANDTHS_PER_NOTCH } else { LINE_THOUSANDTHS_PER_NOTCH };
    assert!(carried.abs() < per, "a carried part is less than a notch");
    let total = i64::from(carried) + i64::from(delta);
    let notches = total / i64::from(per);
    let limit = i64::from(NOTCHES_MAX);
    let (notches, rest) = if notches.abs() > limit {
        (notches.clamp(-limit, limit), 0)
    } else {
        (notches, total % i64::from(per))
    };
    let notches = i32::try_from(notches).expect("clamped to a few notches");
    let rest = i32::try_from(rest).expect("less than a notch");
    assert!(notches.abs() <= NOTCHES_MAX, "a bounded turn");
    assert!(rest.abs() < per, "less than a notch carried");
    assert!(rest == 0 || notches == 0 || (rest > 0) == (notches > 0), "one way at a time");
    (notches, rest)
}

/// What the wheel and the middle button did over one frame's events.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Turns {
    /// Whole wheel notches, positive away from the person (nearer).
    pub notches: i32,
    /// What the grab scroll moved by while the middle button was held, right and down: the
    /// mouse's own counts (`EEUIEGrabScroll::ProcessEvent` 005c8f00 reads them while the pointer
    /// is frozen) when the platform has them, else the pixels the cursor travelled.
    pub grab: (i32, i32),
    /// Whether the edge scroll steps this frame: its 25 ms poll fired with the cursor on an
    /// edge (`crate::presses::EdgePoll`, set by [`edge`]).
    pub edge: bool,
}

/// Whether the edge scroll steps this frame, with the cursor at `mouse` on a `size` frame at
/// `now` milliseconds, by `poll` (`EEAScroll::SetEdgeScrollDirections_004051a0`). A mouse not
/// yet seen, at `(-1, -1)`, or off the frame is on no edge.
pub fn edge(
    poll: &mut crate::presses::EdgePoll,
    mouse: (i32, i32),
    size: (u32, u32),
    now: u32,
) -> bool {
    let (w, h) = (i32::try_from(size.0).unwrap_or(i32::MAX), i32::try_from(size.1).unwrap_or(0));
    let inside = (0..w).contains(&mouse.0) && (0..h).contains(&mouse.1);
    let on_edge = inside && view::steering::edge_directions(mouse, size) != (0, 0);
    let steps = poll.update(on_edge, now);
    assert!(!steps || on_edge, "only on an edge");
    assert!(on_edge || !inside || mouse.0 > 0, "the left column is an edge");
    steps
}

/// The wheel's carried part of a notch, and where the middle button holds the cursor.
#[derive(Debug, Default)]
pub struct Hand {
    carried: i32,
    /// Whether the carried part is a trackpad's, in points.
    precise: bool,
    /// The cursor's last position while the middle button is down.
    grabbed: Option<(i32, i32)>,
}

impl Hand {
    /// Whether the middle button holds the view: the pointer is frozen meanwhile
    /// (`platform::Window::set_pointer_frozen`).
    pub fn grabbing(&self) -> bool {
        self.grabbed.is_some()
    }

    /// Takes one frame's events: the wheel's notches, and the grab's travel by the cursor.
    #[cfg(test)]
    pub fn take(&mut self, events: &[Event]) -> Turns {
        self.take_counted(events, None)
    }

    /// As [`Hand::take`], the grab's travel being the mouse's `counts` since the last frame when
    /// the platform has them: those of a frame that began with the button down (the pointer
    /// frozen), the release's frame included, the press's not; the cursor's own travel is
    /// then not used.
    pub fn take_counted(&mut self, events: &[Event], counts: Option<(i64, i64)>) -> Turns {
        let was_grabbing = self.grabbed.is_some();
        let mut turns = self.take_events(events);
        if let Some((x, y)) = counts {
            let clamp = |count: i64| {
                i32::try_from(count).unwrap_or(if count < 0 { i32::MIN } else { i32::MAX })
            };
            turns.grab = if was_grabbing { (clamp(x), clamp(y)) } else { (0, 0) };
        }
        assert!(
            was_grabbing || counts.is_none() || turns.grab == (0, 0),
            "no grab before the press"
        );
        turns
    }

    fn take_events(&mut self, events: &[Event]) -> Turns {
        let mut turns = Turns::default();
        for event in events {
            match *event {
                Event::Wheel { delta_y_thousandths, precise } => {
                    if precise != self.precise {
                        // A part of a notch from the other device is no part of this one.
                        (self.carried, self.precise) = (0, precise);
                    }
                    let (notches, rest) = wheel_notches(self.carried, delta_y_thousandths, precise);
                    self.carried = rest;
                    turns.notches = (turns.notches + notches).clamp(-NOTCHES_MAX, NOTCHES_MAX);
                }
                Event::MouseDown { button: Button::Middle, x, y } => self.grabbed = Some((x, y)),
                Event::MouseMoved { x, y } => self.travel((x, y), &mut turns.grab),
                Event::MouseUp { button: Button::Middle, x, y } => {
                    self.travel((x, y), &mut turns.grab);
                    self.grabbed = None;
                }
                _ => {}
            }
        }
        assert!(self.carried.abs() < PRECISE_THOUSANDTHS_PER_NOTCH, "less than a notch carried");
        assert!(turns.notches.abs() <= NOTCHES_MAX, "a bounded turn");
        let last_middle = events.iter().rev().find_map(|e| match e {
            Event::MouseDown { button: Button::Middle, .. } => Some(true),
            Event::MouseUp { button: Button::Middle, .. } => Some(false),
            _ => None,
        });
        assert!(last_middle.is_none_or(|down| down == self.grabbed.is_some()), "held as last left");
        turns
    }

    /// Adds the cursor's move to `at` to `grab`, while the middle button holds it.
    fn travel(&mut self, at: (i32, i32), grab: &mut (i32, i32)) {
        let Some(from) = self.grabbed else { return };
        let before = *grab;
        grab.0 = grab.0.saturating_add(at.0.saturating_sub(from.0));
        grab.1 = grab.1.saturating_add(at.1.saturating_sub(from.1));
        self.grabbed = Some(at);
        assert_eq!(self.grabbed, Some(at), "the grab follows the cursor");
        assert!(grab.0.abs_diff(before.0) <= at.0.abs_diff(from.0), "no more than the move across");
        assert!(grab.1.abs_diff(before.1) <= at.1.abs_diff(from.1), "no more than the move down");
    }
}

#[cfg(test)]
mod tests {
    use super::{Hand, NOTCHES_MAX, Turns, wheel_notches};
    use platform::{Button, Event};

    /// A mouse wheel's line is a notch; fractions carry to the next event; a trackpad's points
    /// take forty to a notch; a huge turn is the whole zoom range and carries nothing.
    #[test]
    fn wheel_deltas_become_notches() {
        assert_eq!(wheel_notches(0, 1000, false), (1, 0), "a line, a notch");
        assert_eq!(wheel_notches(0, -3000, false), (-3, 0), "back three");
        assert_eq!(wheel_notches(0, 600, false), (0, 600), "part of a notch");
        assert_eq!(wheel_notches(600, 600, false), (1, 200), "the parts add up");
        assert_eq!(wheel_notches(600, -1100, false), (0, -500), "and turn back");
        assert_eq!(wheel_notches(0, 39_000, true), (0, 39_000), "points short of a notch");
        assert_eq!(wheel_notches(39_000, 2_000, true), (1, 1_000), "points make a notch");
        assert_eq!(wheel_notches(0, i32::MAX, false), (NOTCHES_MAX, 0), "clamped");
        assert_eq!(wheel_notches(-999, i32::MIN, false), (-NOTCHES_MAX, 0), "clamped back");
    }

    /// The wheel zooms by `view::steering`'s step a notch: one notch forward from the middle
    /// comes a twentieth nearer.
    #[test]
    fn a_notch_zooms_a_step() {
        let mut hand = Hand::default();
        let wheel = |delta: i32| Event::Wheel { delta_y_thousandths: delta, precise: false };
        let turns = hand.take(&[wheel(400), wheel(700)]);
        assert_eq!(turns.notches, 1, "1.1 lines is a notch");
        let zoom = view::steering::zoom_by_wheel(0.5, turns.notches);
        assert!((zoom - 0.45).abs() < 1.0e-6, "a twentieth nearer");
        assert_eq!(hand.take(&[wheel(900)]).notches, 1, "the tenth carried makes the next");
        let swipe = Event::Wheel { delta_y_thousandths: 1_000, precise: true };
        assert_eq!(hand.take(&[swipe]).notches, 0, "a trackpad's carry starts afresh");
    }

    /// The grab scroll counts the cursor's travel only while the middle button is down, up to
    /// and including its release; moves without it do not grab.
    #[test]
    fn the_middle_button_grabs() {
        let mut hand = Hand::default();
        let free = hand.take(&[Event::MouseMoved { x: 50, y: 50 }]);
        assert_eq!(free, Turns::default(), "no button, no grab");
        let events = [
            Event::MouseDown { button: Button::Middle, x: 100, y: 100 },
            Event::MouseMoved { x: 110, y: 95 },
            Event::MouseMoved { x: 130, y: 90 },
        ];
        assert_eq!(hand.take(&events).grab, (30, -10), "right and up");
        let release = [Event::MouseUp { button: Button::Middle, x: 125, y: 92 }];
        assert_eq!(hand.take(&release).grab, (-5, 2), "the release's own move counts");
        assert_eq!(hand.take(&[Event::MouseMoved { x: 0, y: 0 }]).grab, (0, 0), "let go");
        let left = [Event::MouseDown { button: Button::Left, x: 0, y: 0 }];
        assert_eq!(hand.take(&left), Turns::default(), "the left button does not grab");
    }

    /// With the mouse's counts the grab follows them and not the cursor: a frame that begins
    /// with the button down takes its counts (the release's frame too), the press's frame none,
    /// and the pointer frozen by the grab shows as the hand's `grabbing`.
    #[test]
    fn the_grab_follows_the_counts_when_there_are_some() {
        let mut hand = Hand::default();
        let press = [Event::MouseDown { button: Button::Middle, x: 100, y: 100 }];
        assert_eq!(hand.take_counted(&press, Some((9, 9))).grab, (0, 0), "before the press");
        assert!(hand.grabbing(), "frozen from the press");
        let moved = [Event::MouseMoved { x: 140, y: 100 }];
        assert_eq!(hand.take_counted(&moved, Some((4, -3))).grab, (4, -3), "the counts");
        assert_eq!(hand.take_counted(&[], Some((2, 0))).grab, (2, 0), "no cursor needed");
        let release = [Event::MouseUp { button: Button::Middle, x: 100, y: 100 }];
        assert_eq!(hand.take_counted(&release, Some((1, 1))).grab, (1, 1), "the release's");
        assert!(!hand.grabbing());
        assert_eq!(hand.take_counted(&[], Some((5, 5))).grab, (0, 0), "let go");
        assert_eq!(hand.take_counted(&press, None).grab, (0, 0));
        assert_eq!(hand.take_counted(&moved, None).grab, (40, 0), "no counts, the cursor's");
    }
}
