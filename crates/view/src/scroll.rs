//! Scroll bars and sliders (`notes/interface.md` 6, "Scroll bars and sliders"): a list's
//! vertical bar with its two arrows and its thumb, the wheel over a list, and the options
//! form's horizontal sliders.
//!
//! A list whose lines overflow its page gets a bar 20 pixels wide down its right edge
//! (`UIListBox::CheckScrollBar` 10015499); the text keeps the rest. The bar is an arrow at each
//! end, 20 pixels square, and a slider between them whose thumb is a square as wide as the bar
//! (`UIScrollBar::UIScrollBar` 1007a04e, `UISlider::UISlider` 1007a766). The slider's value is the
//! first line shown. An arrow steps a line when pressed, again after 500 ms and then every 100 ms
//! while it is held and the mouse stays on it (`UIScrollButton::ButtonDown` 1007a6f0); a release
//! on the track pages toward the mouse (`UISlider::ButtonUp` 1007a907); the thumb drags
//! (`MouseLButtonDown` 1007ab3a, `MouseMove` 1007abfa, `GetRangeFromLoc` 1007aa95). The wheel
//! scrolls the list under the mouse a line per poll that saw it turn, whatever the amount
//! (`UIManager::GetMouseWheelScrollAmount` 10078226, `UIListBox::MouseWheelTurned` 10014bdc).

use crate::controls::{CELL, ListBox, bevel, fill, fill_blended};
use crate::interface::{Frame, Picture, blit};
use crate::layout::Rectangle;

/// A scroll bar's thickness, its arrows' side and its thumb's (the constant 20 at 10096398).
pub const SIDE: f32 = CELL;
/// An arrow held repeats first after this long (`UIScrollButton`'s first poll, 500 ms) ...
pub const REPEAT_DELAY_MILLISECONDS: u64 = 500;
/// ... and then this often (its second poll, 100 ms).
pub const REPEAT_PERIOD_MILLISECONDS: u64 = 100;
/// The most steps one hold makes up at once, a bound on a stalled frame's catch-up.
pub const CATCH_UP_STEPS_MAX: u32 = 64;

const _: () = assert!(REPEAT_PERIOD_MILLISECONDS < REPEAT_DELAY_MILLISECONDS);
const _: () = assert!(SIDE > 0.0 && CATCH_UP_STEPS_MAX > 0);

/// `value` rounded down, for the non-negative places and values here (the engine rounds and
/// steps back when it rounded up, `GetLocFromRange` and `GetRangeFromLoc`).
fn whole(value: f32) -> f32 {
    assert!((0.0..16_777_216.0).contains(&value), "a place or a value on a control");
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "checked")]
    #[allow(clippy::cast_precision_loss, reason = "below 2^24")]
    let found = value as u32 as f32;
    assert!(found <= value && value - found < 1.0, "rounded down");
    found
}

/// The parts of a scroll bar a press can land on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The arrow at the top, a line back.
    Up,
    /// The arrow at the bottom, a line on.
    Down,
    /// The track between them, outside the thumb: a page toward the press.
    Track,
    Thumb,
}

/// A list's vertical scroll bar on screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub bar: Rectangle,
    pub up: Rectangle,
    pub down: Rectangle,
    /// Between the arrows: where the thumb travels.
    pub track: Rectangle,
}

impl Bar {
    /// The bar of a list placed at `place`, and the rectangle left to its text: the bar takes
    /// the list's rightmost [`SIDE`] pixels, top to bottom (`CheckScrollBar` 10015499 places it
    /// at the right edge less 20 and narrows the list's background by as much).
    pub fn of_list(place: Rectangle) -> (Rectangle, Bar) {
        assert!(place.right >= place.left && place.bottom >= place.top, "a list with area");
        let left = (place.right - SIDE).max(place.left);
        let bar = Rectangle { left, ..place };
        let up = Rectangle { bottom: (place.top + SIDE).min(place.bottom), ..bar };
        let down = Rectangle { top: (place.bottom - SIDE).max(up.bottom), ..bar };
        let track = Rectangle { top: up.bottom, bottom: down.top, ..bar };
        let text = Rectangle { right: left, ..place };
        assert!(text.right <= bar.left, "the text keeps the rest");
        assert!(track.top <= track.bottom, "the track between the arrows");
        assert!(up.top == place.top && down.bottom == place.bottom, "arrows at the ends");
        (text, Bar { bar, up, down, track })
    }

    /// The thumb's travel: its top's first and last places (the slider's `+0xe4` and `+0xec`).
    fn travel(&self) -> (f32, f32) {
        let first = self.track.top;
        let last = (self.track.bottom - SIDE).max(first);
        assert!(last >= first, "a travel forward");
        assert!(last <= self.track.bottom, "the thumb inside the track");
        (first, last)
    }

    /// The thumb for `list`'s first line shown (`UISlider::GetLocFromRange` 1007aa2d: the
    /// travel's start plus the value times the travel over the range, rounded down; the range's
    /// ends sit at the travel's ends).
    pub fn thumb(&self, list: &ListBox) -> Rectangle {
        let (first, last) = self.travel();
        let range = list.range();
        #[allow(clippy::cast_precision_loss, reason = "a list's lines")]
        let top = if range == 0 || list.top() == 0 {
            first
        } else if list.top() >= range {
            last
        } else {
            first + whole(list.top() as f32 * (last - first) / range as f32)
        };
        let thumb = Rectangle { top, bottom: top + SIDE, ..self.track };
        assert!(thumb.top >= first && thumb.top <= last, "on its travel");
        assert!((thumb.bottom - thumb.top - SIDE).abs() < 1.0e-3, "a square's height");
        thumb
    }

    /// The first line shown for the thumb's top at `top` (`UISlider::GetRangeFromLoc`
    /// 1007aa95: the travel's ends give the range's, and between, the place over the travel
    /// times the range, rounded down).
    pub fn top_for(&self, list: &ListBox, top: f32) -> u32 {
        let (first, last) = self.travel();
        let range = list.range();
        let place = top.clamp(first, last);
        #[allow(clippy::cast_precision_loss, reason = "a list's lines")]
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
        let line = if place >= last {
            range
        } else if place <= first || last <= first {
            0
        } else {
            (whole((place - first) * range as f32 / (last - first)) as u32).min(range)
        };
        assert!(line <= range, "within the range");
        assert!(top > first || line == 0, "the travel's start is the first line");
        line
    }

    /// The part at `(x, y)`, if the point is on the bar.
    pub fn part_at(&self, list: &ListBox, (x, y): (f32, f32)) -> Option<Part> {
        let inside = |r: &Rectangle| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        if !inside(&self.bar) {
            return None;
        }
        let thumb = self.thumb(list);
        let part = if inside(&self.up) {
            Part::Up
        } else if inside(&self.down) {
            Part::Down
        } else if inside(&thumb) {
            Part::Thumb
        } else {
            Part::Track
        };
        assert!(part != Part::Up || y < self.up.bottom, "the top arrow");
        assert!(part != Part::Down || y >= self.down.top, "the bottom arrow");
        Some(part)
    }
}

/// How many steps an arrow held `held` milliseconds has made: one at the press, one more at
/// 500 ms, then one every 100 ms (`UIScrollButton::ButtonDown` 1007a6f0 with its two polls).
pub fn arrow_steps(held_milliseconds: u64) -> u32 {
    let steps = if held_milliseconds < REPEAT_DELAY_MILLISECONDS {
        1
    } else {
        let after = (held_milliseconds - REPEAT_DELAY_MILLISECONDS) / REPEAT_PERIOD_MILLISECONDS;
        u32::try_from(after.min(1 << 24)).expect("bounded") + 2
    };
    assert!(steps >= 1, "the press steps");
    assert!(held_milliseconds >= REPEAT_DELAY_MILLISECONDS || steps == 1, "one before the delay");
    steps
}

/// The lines one poll's wheel turn scrolls: one back for a turn away from the person, one on
/// toward them, whatever its size (`GetMouseWheelScrollAmount` 10078226 gives −1 for a positive
/// turn, 1 for a negative one). `delta` is the poll's summed turn, positive away.
pub fn wheel_lines(delta: i64) -> i32 {
    let lines: i32 = match delta.signum() {
        1 => -1,
        -1 => 1,
        _ => 0,
    };
    assert!(lines.abs() <= 1, "a line a poll at most");
    assert!((delta == 0) == (lines == 0), "a turn scrolls");
    lines
}

/// A press held on a list's scroll bar: which part, when, the steps an arrow has made, and
/// where on the thumb it was taken (`UIScrollBar` `+0xac..+0xae`, the slider's `+0xf0`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scrolling {
    held: Option<Part>,
    since_milliseconds: u64,
    steps: u32,
    grab: f32,
}

impl Scrolling {
    /// The part held, if any.
    pub fn held(&self) -> Option<Part> {
        assert!(self.held.is_some() || self.steps == 0, "steps belong to a hold");
        assert!(self.grab.is_finite(), "a grab on the thumb");
        self.held
    }

    /// The left button went down at `(x, y)` at `now`: an arrow steps once and is held, the
    /// thumb is taken where it was pressed, the track waits for the release. Returns whether
    /// the bar took the press.
    pub fn press(&mut self, (bar, list): (&Bar, &mut ListBox), at: (f32, f32), now: u64) -> bool {
        let Some(part) = bar.part_at(list, at) else { return false };
        let before = list.top();
        *self = Scrolling { held: Some(part), since_milliseconds: now, steps: 0, grab: 0.0 };
        match part {
            Part::Up | Part::Down => {
                step(list, part);
                self.steps = 1;
            }
            Part::Thumb => self.grab = at.1 - bar.thumb(list).top,
            Part::Track => {}
        }
        assert!(self.held == Some(part), "held");
        assert!(list.top().abs_diff(before) <= 1, "a line at most at the press");
        true
    }

    /// The button still held with the mouse at `(x, y)` at `now`: a held arrow makes up the
    /// steps due while the mouse is on it; a held thumb follows the mouse.
    pub fn hold(&mut self, (bar, list): (&Bar, &mut ListBox), at: (f32, f32), now: u64) {
        let Some(part) = self.held else { return };
        match part {
            Part::Up | Part::Down => {
                let arrow = if part == Part::Up { bar.up } else { bar.down };
                let on = at.0 >= arrow.left && at.0 < arrow.right;
                if !(on && at.1 >= arrow.top && at.1 < arrow.bottom) {
                    return;
                }
                let due = arrow_steps(now.saturating_sub(self.since_milliseconds));
                let catch_up = due.saturating_sub(self.steps).min(CATCH_UP_STEPS_MAX);
                for _ in 0..catch_up {
                    step(list, part);
                }
                self.steps = self.steps.max(due);
            }
            Part::Thumb => list.set_top(bar.top_for(list, at.1 - self.grab)),
            Part::Track => {}
        }
        assert!(list.top() <= list.range(), "within the scroll");
        assert_eq!(self.held, Some(part), "still held");
    }

    /// The button came up at `(x, y)`: a press on the track pages toward the release when it
    /// is still on the track (`UISlider::ButtonUp` 1007a907, `DecrementByPageSize` 1007a9b8,
    /// `IncrementByPageSize` 1007ab18). Ends the hold.
    pub fn release(&mut self, (bar, list): (&Bar, &mut ListBox), (x, y): (f32, f32)) {
        let track = bar.track;
        let on_track = x >= track.left && x < track.right && y >= track.top && y < track.bottom;
        if self.held == Some(Part::Track) && on_track {
            let step = i32::try_from(list.page_step()).expect("a page");
            let above = y < bar.thumb(list).top;
            list.scroll(if above { -step } else { step });
        }
        *self = Scrolling::default();
        assert!(self.held.is_none(), "released");
        assert!(list.top() <= list.range(), "within the scroll");
    }
}

/// One line back (the top arrow) or on (the bottom one) (`UIScrollButton::ButtonDown`: the
/// value less one for the arrow built with 1, plus one for the other).
fn step(list: &mut ListBox, part: Part) {
    assert!(matches!(part, Part::Up | Part::Down), "an arrow steps");
    let before = list.top();
    list.scroll(if part == Part::Up { -1 } else { 1 });
    assert!(list.top().abs_diff(before) <= 1, "a line");
}

/// The atlas cells of a vertical bar's arrows, normal and pressed (`UIManager` `+0xd0`, `+0xd4`
/// for the top arrow; `+0xb8`, `+0xbc` for the bottom one), and of the thumb (`+0xd8`, the
/// third row's fifth cell) **[likely: which of each pair is the pressed one, by their looks]**.
pub fn arrow_cell(part: Part, pressed: bool) -> Rectangle {
    assert!(matches!(part, Part::Up | Part::Down), "an arrow");
    let column = match (part, pressed) {
        (Part::Up, false) => 2.0,
        (Part::Up, true) => 3.0,
        (_, false) => 5.0,
        (_, true) => 4.0,
    };
    let found = Rectangle {
        left: column * CELL,
        top: CELL,
        right: (column + 1.0) * CELL,
        bottom: 2.0 * CELL,
    };
    assert!(found.right <= 6.0 * CELL, "inside the atlas's used cells");
    assert!(found.top == CELL, "the second row");
    found
}

/// The thumb's cell: the round stud on the atlas's third row.
pub const THUMB_CELL: Rectangle =
    Rectangle { left: 4.0 * CELL, top: 2.0 * CELL, right: 5.0 * CELL, bottom: 3.0 * CELL };

/// The slider's track colour (a record's slider, drawn as the settings screen draws them) and the
/// bevel's dark and light colours (`notes/interface.md` 6).
pub const TRACK: u32 = 0x0010_1418;
/// A scroll bar's track with nothing set: the bar is a `UIControl` whose background rhombus is
/// black and clear (the constructor 10066f1c, `SetOpacity(0.0)`). A list's and a text label's
/// take the opacity of their record (`scroll_bar_background_opacity`), black, as the original's
/// picture of a briefing shows at 0.5.
pub const TRACK_CLEAR: (u32, f32) = (0, 0.0);
/// The Civilization Builder's lists' track: white at 0.2 (`EECBUIListBox` constructor 00665930
/// calls `SetScrollBarBgColor` with `DAT_009433b0`, set to 1, 1, 1 by `FUN_006658a8`, then
/// `SetScrollBarBgOpacity` with `_DAT_008b8fec`, 0.2).
pub const TRACK_BUILDER: (u32, f32) = (0x00ff_ffff, 0.2);
const BEVEL: (u32, u32) = (0x0059_6564, 0x00b0_c2c1);

/// Draws `list`'s bar: the track, the arrows from the control `atlas` (the held one pressed)
/// and the thumb. Returns the pixels written.
pub fn draw_bar(
    frame: &mut Frame<'_>,
    (bar, list): (&Bar, &ListBox),
    atlas: Picture<'_>,
    (held, track): (Option<Part>, (u32, f32)),
) -> u32 {
    let clip =
        Rectangle { left: 0.0, top: 0.0, right: f32::from(u16::MAX), bottom: f32::from(u16::MAX) };
    assert!((0.0..=1.0).contains(&track.1), "an opacity");
    // The constructors set no border on the bar (`UIControl` 10066f1c), so no bevel.
    let mut written = fill_blended(frame, bar.track, track);
    for (part, place) in [(Part::Up, bar.up), (Part::Down, bar.down)] {
        let cell = arrow_cell(part, held == Some(part));
        written += blit(frame, (place, clip), atlas, cell, true);
    }
    written += blit(frame, (bar.thumb(list), clip), atlas, THUMB_CELL, true);
    assert!(written <= 4 * frame.width * frame.height, "a few layers over the bar");
    assert!(bar.track.top >= bar.bar.top, "the track inside the bar");
    written
}

/// A horizontal slider (`UISlider`, control type 17): its range, its value and the step a
/// click on its track moves it (the record's `start_range`, `end_range`, `current_range` and
/// `page_size`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slider {
    start: i32,
    end: i32,
    value: i32,
    page: i32,
}

impl Slider {
    /// A slider over `start..=end` at `value` (clamped into the range, as `SetRange` 1007afd8
    /// does), stepping `page` on a track click.
    pub fn new(start: i32, end: i32, value: i32, page: i32) -> Slider {
        assert!(start.abs() < 1 << 20 && end.abs() < 1 << 20, "a control's range");
        let end = end.max(start);
        let made = Slider { start, end, value: value.clamp(start, end), page: page.max(1) };
        assert!(made.value >= made.start && made.value <= made.end, "within the range");
        assert!(made.page >= 1, "a click moves it");
        made
    }

    pub fn value(&self) -> i32 {
        assert!(self.value >= self.start && self.value <= self.end, "within the range");
        assert!(self.page >= 1, "a click moves it");
        self.value
    }

    pub fn start(&self) -> i32 {
        assert!(self.start <= self.end, "a range not inverted");
        assert!(self.start.abs() < 1 << 20, "a control's range");
        self.start
    }

    pub fn end(&self) -> i32 {
        assert!(self.start <= self.end, "a range not inverted");
        assert!(self.end.abs() < 1 << 20, "a control's range");
        self.end
    }

    /// Sets the value, clamped to the range (`SetCurrentRangeValue` 1007ad26). Returns whether
    /// it changed (the slider fires 1000 only then, `ChangeRange` 1007a975).
    pub fn set(&mut self, value: i32) -> bool {
        let clamped = value.clamp(self.start, self.end);
        let changed = clamped != self.value;
        self.value = clamped;
        assert!(self.value >= self.start && self.value <= self.end, "within the range");
        assert!(!changed || self.value == clamped, "set");
        changed
    }

    /// The thumb's travel in `place`: its left edge's first and last places; the thumb is a
    /// square as tall as the slider.
    fn travel(place: Rectangle) -> (f32, f32) {
        let side = (place.bottom - place.top).max(1.0);
        let last = (place.right - side).max(place.left);
        assert!(last >= place.left, "a travel forward");
        assert!(side > 0.0, "a thumb with area");
        (place.left, last)
    }

    /// The thumb in `place` (`GetLocFromRange` 1007aa2d).
    pub fn thumb(&self, place: Rectangle) -> Rectangle {
        let (first, last) = Slider::travel(place);
        let span = self.end - self.start;
        #[allow(clippy::cast_precision_loss, reason = "a control's range")]
        let left = if span == 0 || self.value == self.start {
            first
        } else if self.value == self.end {
            last
        } else {
            first + whole((self.value - self.start) as f32 * (last - first) / span as f32)
        };
        let side = (place.bottom - place.top).max(1.0);
        let thumb =
            Rectangle { left, top: place.top, right: left + side, bottom: place.top + side };
        assert!(thumb.left >= first && thumb.left <= last, "on its travel");
        assert!(thumb.right <= place.right + 1.0e-3, "inside the slider");
        thumb
    }

    /// The value for the thumb's left edge at `left` (`GetRangeFromLoc` 1007aa95).
    pub fn value_at(&self, place: Rectangle, left: f32) -> i32 {
        let (first, last) = Slider::travel(place);
        let at = left.clamp(first, last);
        let span = self.end - self.start;
        #[allow(clippy::cast_precision_loss, reason = "a control's range")]
        #[allow(clippy::cast_possible_truncation, reason = "within the range")]
        let value = if at >= last {
            self.end
        } else if at <= first || last <= first {
            self.start
        } else {
            self.start + whole((at - first) * span as f32 / (last - first)) as i32
        };
        let value = value.clamp(self.start, self.end);
        assert!(value >= self.start && value <= self.end, "within the range");
        assert!(left > first || value == self.start, "the travel's start is the range's");
        value
    }

    /// A release on the track at `x`, off the thumb: a page down below the thumb's left edge,
    /// up from it (`UISlider::ButtonUp` 1007a907). Returns whether the value changed.
    pub fn page_toward(&mut self, place: Rectangle, x: f32) -> bool {
        let thumb = self.thumb(place);
        let target = if x < thumb.left { self.value - self.page } else { self.value + self.page };
        let changed = self.set(target);
        assert!(!changed || (self.value - target).abs() <= self.page, "a page at most");
        assert!(self.value >= self.start && self.value <= self.end, "within the range");
        changed
    }

    /// Draws the slider in `place`: a sunken track and the thumb from the control `atlas`.
    /// Returns the pixels written.
    pub fn draw(&self, frame: &mut Frame<'_>, place: Rectangle, atlas: Picture<'_>) -> u32 {
        let clip = Rectangle {
            left: 0.0,
            top: 0.0,
            right: f32::from(u16::MAX),
            bottom: f32::from(u16::MAX),
        };
        let mut written = fill(frame, place, TRACK);
        written += bevel(frame, place, 1, (false, BEVEL));
        written += blit(frame, (self.thumb(place), clip), atlas, THUMB_CELL, true);
        assert!(written <= 4 * frame.width * frame.height, "a few layers");
        assert!(place.right >= place.left, "a slider with a width");
        written
    }
}

#[cfg(test)]
mod tests;
