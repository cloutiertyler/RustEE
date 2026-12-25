//! The engine's standard controls (`notes/interface.md` 6): how buttons, check boxes, radio
//! buttons, text boxes and lists look in their states, and what a click or a key does to them.
//!
//! The pictures come from the engine's control atlas (`textures\UIControls`), cut into 20-texel
//! cells at fixed places when the interface starts (`UIManager::UIManager`, 100769a4). A button's
//! bevel is raised at rest and sunken while pressed; a pressed caption moves a pixel right and
//! down. The input half holds no pixels: it is the state each control keeps, and its rules.

use crate::interface::{Frame, Picture, Primitive, blit};
use crate::layout::Rectangle;

/// The side of a cell of the control atlas, in texels (the constant at 10096398).
pub const CELL: f32 = 20.0;

/// The longest text a text box holds: the most any record asks for (`max_characters`, 255).
pub const TEXT_CHARACTERS_MAX: u32 = 255;

/// How long the caret stays on, then off (`UIEditBox`'s blink poll of 500 ms).
pub const CARET_BLINK_MILLISECONDS: u64 = 500;

const _: () = assert!(CELL > 0.0 && TEXT_CHARACTERS_MAX > 0);
const _: () = assert!(CARET_BLINK_MILLISECONDS > 0);

/// The states a button draws in (`UIButton` `+0xc8`): 0 at rest, 1 focused (the form's tab stop,
/// with the form showing focus), 2 pressed (the left button went down on it and the mouse is
/// still over it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Normal,
    Focused,
    Pressed,
}

impl State {
    /// Whether the bevel is raised: a button's border type is 1 at rest and after release, and 0
    /// once pressed (`ButtonDown` 10064f39, `ButtonUp` 10064fac); `UIControl::DrawBorder`
    /// (100673c9) draws type 1 light at the top and left, type 0 dark there.
    pub fn raised(self) -> bool {
        let raised = self != State::Pressed;
        assert!(raised || self == State::Pressed, "only a press sinks the bevel");
        assert!(!raised || matches!(self, State::Normal | State::Focused));
        raised
    }

    /// How far the caption moves right and down: one pixel while pressed (`UIButton::CopyData`,
    /// 10065057, adds the constant 1 at 10094508 to the text's place in state 2).
    pub fn caption_offset(self) -> f32 {
        let offset = if self == State::Pressed { 1.0 } else { 0.0 };
        assert!(offset == 0.0 || offset == 1.0, "a pixel or none");
        assert!((offset > 0.0) == (self == State::Pressed), "only pressed captions move");
        offset
    }

    /// Whether the caption takes the focused colour: in states 1 and 2 (`CopyData`), the
    /// colour the factory sets from the record (`CreateButton` 10068776).
    pub fn highlighted(self) -> bool {
        let lit = matches!(self, State::Focused | State::Pressed);
        assert!(lit != (self == State::Normal), "every state but rest");
        assert!(!lit || self != State::Normal);
        lit
    }
}

/// One cell of the control atlas, at column `column` and row `row` in cells.
fn cell(column: u8, row: u8) -> Rectangle {
    assert!(column < 6 && row < 3, "the atlas's used cells");
    let (left, top) = (f32::from(column) * CELL, f32::from(row) * CELL);
    let found = Rectangle { left, top, right: left + CELL, bottom: top + CELL };
    assert!(found.right <= 6.0 * CELL && found.bottom <= 3.0 * CELL, "inside 120 × 60 texels");
    found
}

/// A check box's cell: ticked at (0, 0) and pressed at (20, 0), clear at (40, 0) and pressed at
/// (60, 0) (`UIManager` `+0xe4`, `+0xe8`, `+0xdc`, `+0xe0`; `UICheckBox::SetChecked` 10065934
/// swaps them as the box changes).
pub fn check_box_cell(checked: bool, pressed: bool) -> Rectangle {
    let column = u8::from(!checked) * 2 + u8::from(pressed);
    let found = cell(column, 0);
    assert!(column < 4, "the first four cells");
    assert!((found.left < 2.0 * CELL) == checked, "ticked cells first");
    found
}

/// A radio button's cell: chosen at (80, 0) and pressed at (100, 0), not chosen at (0, 20) and
/// pressed at (20, 20) (`UIManager` `+0xfc`, `+0x100`, `+0xf4`, `+0xf8`, as `UIRadioButton`'s
/// constructor 1007946c and `Check` 10079670 swap them).
pub fn radio_cell(checked: bool, pressed: bool) -> Rectangle {
    let found = if checked { cell(4 + u8::from(pressed), 0) } else { cell(u8::from(pressed), 1) };
    assert!((found.top == 0.0) == checked, "chosen cells on the first row");
    assert!(found.right - found.left == CELL, "one cell");
    found
}

/// A combo box's button: at rest (80, 20), pressed (100, 20) (`UIManager` `+0xbc` and `+0xb8`,
/// cut by `UIManager::UIManager` 100769a4 and handed to the combo's button by `UIComboBox`'s
/// constructor 10065bda).
pub fn combo_cell(pressed: bool) -> Rectangle {
    let found = cell(4 + u8::from(pressed), 1);
    assert!(found.top == CELL, "on the second row");
    assert!(found.left >= 4.0 * CELL, "after the radio buttons and the scroll arrows");
    found
}

/// Where a check box's or radio button's picture goes inside its control `place`: inset by the
/// border, `CELL` pixels square and centred down a taller control; or, `scaled` (the record's
/// `scale_font`), as tall as the control less its borders and as wide (`UICheckBox` 10065675,
/// `DrawPolygons` 10065888 scales the picture by the height times 0.05).
pub fn box_place(place: Rectangle, border: u32, scaled: bool) -> Rectangle {
    assert!(border <= 8, "a thin border");
    #[allow(clippy::cast_precision_loss, reason = "a few pixels")]
    let inset = border as f32;
    let height = place.bottom - place.top - 2.0 * inset;
    let side = if scaled { height.max(1.0) } else { CELL };
    let down = if !scaled && height > CELL { (height - CELL) * 0.5 } else { 0.0 };
    let left = place.left + inset;
    let top = place.top + inset + down;
    let found = Rectangle { left, top, right: left + side, bottom: top + side };
    assert!(found.right > found.left && found.bottom > found.top, "a picture with area");
    assert!(found.left >= place.left && found.top >= place.top, "inside the control");
    found
}

/// Draws a check box's or radio button's `cell` of the control `atlas` into `place` (see
/// [`box_place`]), over what is there by the atlas's alpha. Returns the pixels written.
pub fn draw_box(
    frame: &mut Frame<'_>,
    place: Rectangle,
    (atlas, region): (Picture<'_>, Rectangle),
    (border, scaled): (u32, bool),
) -> u32 {
    assert!(region.right - region.left == CELL, "a cell across");
    assert!(region.bottom - region.top == CELL, "and down");
    let target = box_place(place, border, scaled);
    let clip =
        Rectangle { left: 0.0, top: 0.0, right: f32::from(u16::MAX), bottom: f32::from(u16::MAX) };
    let written = blit(frame, (target, clip), atlas, region, true);
    assert!(written <= frame.width * frame.height, "within the frame");
    written
}

/// Fills `target`, clipped to the frame, with `colour` (`0x00RRGGBB`). Returns the pixels
/// written.
pub fn fill(frame: &mut Frame<'_>, target: Rectangle, colour: u32) -> u32 {
    assert_eq!(colour >> 24, 0, "a colour without alpha");
    assert_eq!(frame.pixels.len(), (frame.width * frame.height) as usize, "a whole frame");
    let [x0, y0, x1, y1] = crate::interface::clipped(target, (frame.width, frame.height));
    if let Some(quads) = frame.quads() {
        let area = x1.saturating_sub(x0) * y1.saturating_sub(y0);
        if area > 0 {
            let pixels = [x0, y0, x1, y1];
            quads.record(Primitive::Rectangle { pixels, colour, alpha: 255 });
        }
        return area;
    }
    let mut written = 0u32;
    for y in y0..y1 {
        for x in x0..x1 {
            frame.pixels[(y * frame.width + x) as usize] = colour;
            written += 1;
        }
    }
    assert_eq!(written, x1.saturating_sub(x0) * y1.saturating_sub(y0), "the clipped rectangle");
    assert!(written <= frame.width * frame.height, "each pixel once");
    written
}

/// Fills `target`, clipped to the frame, with `colour` blended over what is there at `opacity`
/// (a control's background rhombus, `UIControl::SetBgOpacity` 1000c239). Returns the pixels
/// written.
pub fn fill_blended(
    frame: &mut Frame<'_>,
    target: Rectangle,
    (colour, opacity): (u32, f32),
) -> u32 {
    assert!((0.0..=1.0).contains(&opacity), "an opacity");
    assert_eq!(colour >> 24, 0, "a colour without alpha");
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
    let alpha = (opacity * 255.0 + 0.5) as u32;
    let [x0, y0, x1, y1] = crate::interface::clipped(target, (frame.width, frame.height));
    let area = x1.saturating_sub(x0) * y1.saturating_sub(y0);
    if let Some(quads) = frame.quads() {
        if area > 0 {
            quads.record(Primitive::Rectangle { pixels: [x0, y0, x1, y1], colour, alpha });
        }
        return area;
    }
    for y in y0..y1 {
        for x in x0..x1 {
            let at = (y * frame.width + x) as usize;
            frame.pixels[at] = crate::interface::blend_over(frame.pixels[at], colour, alpha);
        }
    }
    assert!(area <= frame.width * frame.height, "each pixel once");
    area
}

/// A control's bevel, as `UIControl::DrawBorder` (100673c9) draws it: `thickness` lines inside
/// `place`, the top and left ones light and the bottom and right ones dark when `raised`, the
/// other way round when not. `colours` are the dark and the light border colours. Returns the
/// pixels written.
pub fn bevel(
    frame: &mut Frame<'_>,
    place: Rectangle,
    thickness: u32,
    look: (bool, (u32, u32)),
) -> u32 {
    let written = bevel_blended(frame, place, thickness, look, 1.0);
    assert!(thickness <= 8, "a thin border");
    assert!(thickness > 0 || written == 0, "no border, no lines");
    written
}

/// [`bevel`] with its lines blended at `opacity`, the control's border opacity
/// (`UIControl::SetBorderOpacity` 1000c2a3, 1 unless code sets it).
pub fn bevel_blended(
    frame: &mut Frame<'_>,
    place: Rectangle,
    thickness: u32,
    (raised, (dark, light)): (bool, (u32, u32)),
    opacity: f32,
) -> u32 {
    assert!(thickness <= 8, "a thin border");
    assert!((0.0..=1.0).contains(&opacity), "an opacity");
    assert!(dark >> 24 == 0 && light >> 24 == 0, "plain colours");
    let (near, far) = if raised { (light, dark) } else { (dark, light) };
    let line_of = |frame: &mut Frame<'_>, rule: Rectangle, colour: u32| {
        if opacity < 1.0 {
            fill_blended(frame, rule, (colour, opacity))
        } else {
            fill(frame, rule, colour)
        }
    };
    let mut written = 0u32;
    #[allow(clippy::cast_precision_loss, reason = "a few pixels")]
    for line in (0..thickness).map(|n| n as f32) {
        let (left, top, right, bottom) = (place.left, place.top, place.right, place.bottom);
        let rule =
            |l: f32, t: f32, r: f32, b: f32| Rectangle { left: l, top: t, right: r, bottom: b };
        written += line_of(frame, rule(left, top + line, right, top + line + 1.0), near);
        written += line_of(frame, rule(left + line, top, left + line + 1.0, bottom), near);
        written += line_of(frame, rule(left, bottom - line - 1.0, right, bottom - line), far);
        written += line_of(frame, rule(right - line - 1.0, top, right - line, bottom), far);
    }
    assert!(written <= 4 * thickness * (frame.width + frame.height), "lines along the edges");
    assert!(thickness > 0 || written == 0, "no border, no lines");
    written
}

/// Fills a list's selected row, `bounds`, with `colour`: its rectangle ends a pixel short of the
/// next row (`UIListBox::UpdateVisibleRows`, 0059d5fb and its other instances, take 1.0 off
/// the foot), which the focus's outline covers where it shows. Returns the pixels written.
pub fn fill_line(frame: &mut Frame<'_>, bounds: Rectangle, colour: u32) -> u32 {
    assert!(bounds.bottom >= bounds.top + 1.0, "a row of a pixel at least");
    let shown = Rectangle { bottom: bounds.bottom - 1.0, ..bounds };
    let written = fill(frame, shown, colour);
    assert!(written <= frame.width * frame.height, "within the frame");
    written
}

/// A one-pixel outline just inside `target` in `colour`: a list's focused row
/// (`UIListBox::DrawPolygons` 10014891). Returns the pixels written.
pub fn outline(frame: &mut Frame<'_>, target: Rectangle, colour: u32) -> u32 {
    let (left, top, right, bottom) = (target.left, target.top, target.right, target.bottom);
    let rule = |l: f32, t: f32, r: f32, b: f32| Rectangle { left: l, top: t, right: r, bottom: b };
    let mut written = fill(frame, rule(left, top, right, top + 1.0), colour);
    written += fill(frame, rule(left, bottom - 1.0, right, bottom), colour);
    written += fill(frame, rule(left, top + 1.0, left + 1.0, bottom - 1.0), colour);
    written += fill(frame, rule(right - 1.0, top + 1.0, right, bottom - 1.0), colour);
    assert!(written <= 2 * (frame.width + frame.height), "a frame's edges");
    assert!(target.right > target.left || written == 0, "no area, no outline");
    written
}

/// The caret: a vertical line one pixel wide at `x`, from `top` down `height` pixels, in
/// `colour` (`UIEditBox::CopyData` 1006b551 places the line at the caret's character, as tall as
/// the font's line). Returns the pixels written.
pub fn caret(frame: &mut Frame<'_>, (x, top, height): (f32, f32, f32), colour: u32) -> u32 {
    assert!((0.0..1024.0).contains(&height), "a line's height");
    let line = Rectangle { left: x, top, right: x + 1.0, bottom: top + height };
    let written = fill(frame, line, colour);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "bounded")]
    let most = height as u32 + 1;
    assert!(written <= most, "a pixel a row");
    written
}

/// Whether the caret shows `elapsed` milliseconds after the box took the keyboard: on for 500,
/// off for 500 (`UIEditBox::CopyData` toggles it each time its 500 ms poll fires).
pub fn caret_on(elapsed_milliseconds: u64) -> bool {
    let phase = elapsed_milliseconds / CARET_BLINK_MILLISECONDS;
    let on = phase % 2 == 0;
    assert!(elapsed_milliseconds >= CARET_BLINK_MILLISECONDS || on, "on at first");
    assert!(phase <= elapsed_milliseconds, "a phase of whole periods");
    on
}

/// What a check box or radio button reports as it changes (`UIControl::FireTriggerEvent`):
/// 1001 checked, 1002 unchecked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    Checked = 1001,
    Unchecked = 1002,
}

/// A check box's state (`UICheckBox` `+0x108` checked, `+0x10b` disabled).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CheckBox {
    pub checked: bool,
    pub disabled: bool,
}

impl CheckBox {
    /// A click released on the box: it flips, unless disabled (`ToggleCheck` 10065b71,
    /// `SetChecked`). Returns the trigger fired, or `None` for a disabled box.
    pub fn toggle(&mut self) -> Option<Trigger> {
        if self.disabled {
            return None;
        }
        let was = self.checked;
        self.checked = !was;
        let trigger = if self.checked { Trigger::Checked } else { Trigger::Unchecked };
        assert_ne!(self.checked, was, "a toggle flips");
        assert_eq!(trigger == Trigger::Checked, self.checked, "the trigger says which way");
        Some(trigger)
    }
}

/// The run of radio buttons around `index` among a form's controls in form order (`radios[i]`:
/// whether control `i` is a radio button): `UIRadioButton::RemoveOtherChecks` (10079862) walks
/// back and forward from the button until a control that is not one, so a group is a run of
/// neighbours. Returns the run as `start..end`.
pub fn radio_run(radios: &[bool], index: u32) -> (u32, u32) {
    assert!((index as usize) < radios.len(), "a control of the form");
    assert!(radios[index as usize], "a radio button's run");
    let mut start = index;
    for _ in 0..radios.len() {
        if start == 0 || !radios[start as usize - 1] {
            break;
        }
        start -= 1;
    }
    let mut end = index + 1;
    for _ in 0..radios.len() {
        if end as usize >= radios.len() || !radios[end as usize] {
            break;
        }
        end += 1;
    }
    assert!(start <= index && index < end, "the run holds the button");
    assert!(radios[start as usize..end as usize].iter().all(|r| *r), "radio buttons only");
    (start, end)
}

/// A click released on radio button `index` of its run (`checked`, one flag per button of the
/// run): it is chosen and every other in the run is cleared (`Check` 10079670 calls
/// `RemoveOtherChecks`). Returns the trigger for the button clicked, `None` when it was already
/// chosen (`Check` does nothing then).
pub fn check_radio(checked: &mut [bool], index: u32) -> Option<Trigger> {
    assert!((index as usize) < checked.len(), "a button of the run");
    assert!(checked.len() <= 256, "a form's run");
    if checked[index as usize] {
        return None;
    }
    for (at, flag) in checked.iter_mut().enumerate() {
        *flag = at == index as usize;
    }
    assert!(checked[index as usize], "the clicked one is chosen");
    assert_eq!(checked.iter().filter(|c| **c).count(), 1, "and only it");
    Some(Trigger::Checked)
}

/// One control of a form as tabbing sees it (`UIForm::Tab` 1007246c): whether it is shown (its
/// display mode 1 and its entity group enabled), whether it takes the focus (`GetTabable`:
/// false for labels, scroll bars, sliders and status bars, true for the rest), and, for a radio
/// button, whether it is checked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stop {
    pub shown: bool,
    pub tabable: bool,
    pub radio: bool,
    pub checked: bool,
}

/// The most controls a form holds for tabbing.
pub const STOPS_MAX: u32 = 4096;

/// The number of `stops`, checked against [`STOPS_MAX`].
fn stop_count(stops: &[Stop]) -> u32 {
    let count = u32::try_from(stops.len()).unwrap_or(u32::MAX);
    assert!(count <= STOPS_MAX, "a form's controls");
    assert_eq!(count as usize, stops.len(), "counted exactly");
    count
}

/// The form's first tab stop when tabbing is switched on (`UIForm::SetTabbing` 1007228f): the
/// first control, in form order, that takes the focus.
pub fn first_stop(stops: &[Stop]) -> Option<u32> {
    let count = stop_count(stops);
    let found = (0..count).find(|at| stops[*at as usize].tabable);
    assert!(found.is_none_or(|at| stops[at as usize].tabable), "a control that takes focus");
    assert!(found.is_none_or(|at| at < count), "found among the controls");
    found
}

/// The run of radio buttons around `at` (`start..end`), as [`radio_run`] finds it.
fn stop_run(stops: &[Stop], at: u32) -> (u32, u32) {
    let count = stop_count(stops);
    assert!(at < count && stops[at as usize].radio, "a radio button's run");
    let mut start = at;
    for _ in 0..count {
        if start == 0 || !stops[start as usize - 1].radio {
            break;
        }
        start -= 1;
    }
    let mut end = at + 1;
    for _ in 0..count {
        if end >= count || !stops[end as usize].radio {
            break;
        }
        end += 1;
    }
    assert!(start <= at && at < end && end <= count, "the run holds the button");
    (start, end)
}

/// The control after (or, `backward`, before) `at` in form order, wrapping round the form; from
/// a radio button, the one past its whole run.
fn next_stop(stops: &[Stop], at: u32, backward: bool) -> u32 {
    let count = stop_count(stops);
    assert!(at < count, "a control of the form");
    let (start, end) = if stops[at as usize].radio { stop_run(stops, at) } else { (at, at + 1) };
    let next = if backward { start.checked_sub(1).unwrap_or(count - 1) } else { end % count };
    assert!(next < count, "a control of the form");
    assert!(next != at || count == 1 || end - start == count, "moves unless alone");
    next
}

/// Where Tab (or Shift+Tab, `backward`: `UIForm::ShiftTab` 10072370) moves the focus from
/// `current`: the next control in form order, wrapping, that is shown and takes the focus. A run
/// of radio buttons is one stop: leaving one skips the rest of its run, and entering a run lands
/// on its checked button (`CheckedRadioButton` 10070140), if it has one. With no other stop the
/// focus stays.
pub fn tab(stops: &[Stop], current: u32, backward: bool) -> u32 {
    let count = stop_count(stops);
    assert!(current < count, "the focus is on a control of the form");
    let mut at = next_stop(stops, current, backward);
    for _ in 0..=count {
        if at == current {
            break;
        }
        let stop = stops[at as usize];
        if stop.shown && stop.tabable {
            if !stop.radio {
                return at;
            }
            let (start, end) = stop_run(stops, at);
            let checked = (start..end).find(|i| stops[*i as usize].checked).unwrap_or(at);
            assert!((start..end).contains(&checked), "within the run");
            return checked;
        }
        at = next_stop(stops, at, backward);
    }
    assert!(current < count, "the focus stays on a control");
    current
}

/// A list's state (`UIListBox<UWideString>`): how many lines, the first one shown (the scroll
/// bar's value), how many fit (`+0x11c`), and the selected one (`+0x120`, with `+0x133`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListBox {
    count: u32,
    top: u32,
    page: u32,
    selected: Option<u32>,
}

impl ListBox {
    /// A list of `count` lines of which `page` fit, nothing selected, scrolled to the top.
    pub fn new(count: u32, page: u32) -> ListBox {
        assert!(count < 1 << 20, "a list's lines");
        let made = ListBox { count, top: 0, page: page.max(1), selected: None };
        assert!(made.page >= 1, "a line fits at least");
        assert!(made.top_most() <= count, "scrolls within the lines");
        made
    }

    pub fn count(&self) -> u32 {
        assert!(self.count < 1 << 20, "a list's lines");
        assert!(self.top <= self.count, "scrolled within the lines");
        self.count
    }

    /// The first line shown.
    pub fn top(&self) -> u32 {
        assert!(self.top <= self.count, "scrolled within the lines");
        assert!(self.page >= 1, "a line fits at least");
        self.top
    }

    pub fn page(&self) -> u32 {
        assert!(self.page >= 1, "a line fits at least");
        assert!(self.page < 1 << 20, "a screen's lines");
        self.page
    }

    pub fn selected(&self) -> Option<u32> {
        assert!(self.selected.is_none_or(|s| s < self.count), "a line of the list");
        assert!(self.count < 1 << 20, "a list's lines");
        self.selected
    }

    /// Shows `page` lines at once from now on (a screen of another height), the selection kept
    /// and the scroll within the lines.
    pub fn set_page(&mut self, page: u32) {
        self.page = page.max(1);
        self.top = self.top.min(self.top_most());
        assert!(self.page >= 1, "a line fits at least");
        assert!(self.top <= self.top_most(), "within the scroll");
    }

    /// The furthest the list scrolls: its last page at the bottom.
    fn top_most(&self) -> u32 {
        let most = self.count.saturating_sub(self.page);
        assert!(most <= self.count, "within the lines");
        assert!(most + self.page >= self.count, "the last page shows the last line");
        most
    }

    /// The line `offset` pixels below the text's top shows, rows `row_height` high; `None` past
    /// the page or the lines (`MouseLButtonUp` 1001508a, `MouseMove` 10015244).
    pub fn line_at(&self, offset: f32, row_height: f32) -> Option<u32> {
        assert!(row_height > 0.0 && row_height.is_finite(), "rows with height");
        if offset.is_nan() || offset < 0.0 {
            return None;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "checked")]
        let row = (offset / row_height).min(f32::from(u16::MAX)) as u32;
        let line = (row < self.page).then_some(self.top + row).filter(|l| *l < self.count);
        assert!(line.is_none_or(|l| l >= self.top && l < self.top + self.page), "on the page");
        assert!(line.is_none_or(|l| l < self.count), "a line of the list");
        line
    }

    /// Selects `line`, scrolling so it shows; a line past the end is refused. Returns whether
    /// the selection changed.
    pub fn select(&mut self, line: u32) -> bool {
        if line >= self.count {
            return false;
        }
        let changed = self.selected != Some(line);
        self.selected = Some(line);
        if line < self.top {
            self.top = line;
        } else if line >= self.top + self.page {
            self.top = line + 1 - self.page;
        }
        assert!(self.top <= line && line < self.top + self.page, "the selection shows");
        assert!(self.top <= self.top_most(), "within the scroll");
        changed
    }

    /// The Down key: the next line, if there is one (`ProcessDown` 10015318); with none
    /// selected, the first.
    pub fn down(&mut self) -> bool {
        let next = self.selected.map_or(0, |s| s + 1);
        let changed = self.select(next);
        assert!(changed || self.count == 0 || self.selected == Some(self.count - 1), "at the end");
        assert!(self.selected.is_none_or(|s| s < self.count));
        changed
    }

    /// The Up key: the line before, if there is one (`ProcessUp` 10015414).
    pub fn up(&mut self) -> bool {
        let Some(before) = self.selected.and_then(|s| s.checked_sub(1)) else { return false };
        let changed = self.select(before);
        assert!(changed, "a line above always exists here");
        assert_eq!(self.selected, Some(before));
        changed
    }

    /// Home and End: the first or the last line (`ProcessHome` 100153d6, `ProcessEnd`
    /// 10015381).
    pub fn first(&mut self) -> bool {
        let changed = self.select(0);
        assert!(self.count == 0 || self.top == 0, "scrolled to the top");
        assert!(self.count == 0 || self.selected == Some(0));
        changed
    }

    pub fn last(&mut self) -> bool {
        let changed = self.count > 0 && self.select(self.count - 1);
        assert!(self.count == 0 || self.top == self.top_most(), "scrolled to the bottom");
        assert!(self.count == 0 || self.selected == Some(self.count - 1));
        changed
    }

    /// Scrolls by `lines` (the scroll bar's `IncrementBy`, as the wheel turns it,
    /// `MouseWheelTurned` 10014bdc), within the first and the last page; the selection stays.
    pub fn scroll(&mut self, lines: i32) {
        let selected = self.selected;
        let moved = i64::from(self.top) + i64::from(lines);
        let top = moved.clamp(0, i64::from(self.top_most()));
        self.top = u32::try_from(top).expect("clamped to the lines");
        assert!(self.top <= self.top_most(), "within the scroll");
        assert_eq!(self.selected, selected, "scrolling keeps the selection");
    }

    /// Whether the lines overflow the page, so the list has a scroll bar (`CheckScrollBar`
    /// 10015499 makes one only then).
    pub fn scrolls(&self) -> bool {
        let scrolls = self.count > self.page;
        assert!(scrolls == (self.top_most() > 0), "a bar exactly when it can scroll");
        assert!(scrolls || self.top == 0, "a list that fits stays at its top");
        scrolls
    }

    /// The furthest the list scrolls: the scroll bar's range, 0 to this (`CheckScrollBar`
    /// sets the slider's range to the lines less the page).
    pub fn range(&self) -> u32 {
        let range = self.top_most();
        assert!(range < self.count.max(1), "less than the lines");
        assert!(range == 0 || self.scrolls(), "a range only when scrolling");
        range
    }

    /// How far a click on the bar's track scrolls: a page less one line, or one line for a
    /// one-line page (`CheckScrollBar` gives the slider `+0xd4` the page less one when the
    /// page is over one).
    pub fn page_step(&self) -> u32 {
        let step = if self.page > 1 { self.page - 1 } else { self.page };
        assert!(step >= 1, "a step scrolls");
        assert!(step <= self.page, "no more than a page");
        step
    }

    /// Takes `line` out of the list (`UIListBox<UWideString>::DeleteLine` 10014803): a selection
    /// after it moves up with its line; the selected line itself leaves the selection on the
    /// line that takes its place, or on the line before when it was the last; then the scroll
    /// bar is checked again (`CheckScrollBar`), which keeps the first line shown within the last
    /// page. A list left empty has nothing selected **[likely: the original keeps the index and
    /// its flag, which `GetCurrentSelection` refuses past the lines]**. A line past the end is
    /// refused.
    pub fn delete_line(&mut self, line: u32) -> bool {
        if line >= self.count {
            return false;
        }
        self.count -= 1;
        self.selected = match self.selected {
            Some(s) if s > line || (s == self.count && s > 0) => Some(s - 1),
            Some(s) if s < self.count => Some(s),
            _ => None,
        };
        self.top = self.top.min(self.top_most());
        assert!(self.selected.is_none_or(|s| s < self.count), "a line of the list");
        assert!(self.top <= self.top_most(), "within the scroll");
        true
    }

    /// Scrolls so `top` is the first line shown, within the first and the last page (the
    /// slider's `SetCurrentRangeValue` 1007ad26 clamps the value to its range).
    pub fn set_top(&mut self, top: u32) {
        let selected = self.selected;
        self.top = top.min(self.top_most());
        assert!(self.top <= self.top_most(), "within the scroll");
        assert!(top < self.top_most() || self.top == self.top_most(), "clamped at the end");
        assert_eq!(self.selected, selected, "scrolling keeps the selection");
    }
}

/// A single-line text box's state (`UIEditBox`, single line: `+0x1d7`): its characters, the caret
/// (`+0x1c8`) and the most it takes (`+0x190`, the record's `max_characters`), digits only when
/// numeric (`+0x1d6`).
#[derive(Clone, Copy, Debug)]
pub struct TextBox {
    characters: [char; TEXT_CHARACTERS_MAX as usize],
    length: u32,
    caret: u32,
    limit: u32,
    numeric: bool,
}

impl TextBox {
    /// An empty box taking up to `limit` characters (at most [`TEXT_CHARACTERS_MAX`]).
    pub fn new(limit: u32, numeric: bool) -> TextBox {
        let made = TextBox {
            characters: ['\0'; TEXT_CHARACTERS_MAX as usize],
            length: 0,
            caret: 0,
            limit: limit.min(TEXT_CHARACTERS_MAX),
            numeric,
        };
        assert!(made.limit <= TEXT_CHARACTERS_MAX, "within the buffer");
        assert!(made.length == 0 && made.caret == 0, "empty");
        made
    }

    /// The characters typed.
    pub fn text(&self) -> &[char] {
        assert!(self.length <= self.limit, "within the limit");
        assert!(self.caret <= self.length, "the caret within the text");
        &self.characters[..self.length as usize]
    }

    /// Where the caret is: before the character at this index.
    pub fn caret(&self) -> u32 {
        assert!(self.caret <= self.length, "within the text");
        assert!(self.length <= self.limit, "the text within the limit");
        self.caret
    }

    pub fn limit(&self) -> u32 {
        assert!(self.limit <= TEXT_CHARACTERS_MAX, "a box's room");
        assert!(self.length <= self.limit, "within the limit");
        self.limit
    }

    /// A new limit; text past it is cut.
    pub fn set_limit(&mut self, limit: u32) {
        self.limit = limit.min(TEXT_CHARACTERS_MAX);
        self.length = self.length.min(self.limit);
        self.caret = self.caret.min(self.length);
        assert!(self.length <= self.limit && self.caret <= self.length);
    }

    /// Empties the box.
    pub fn clear(&mut self) {
        self.length = 0;
        self.caret = 0;
        assert!(self.text().is_empty(), "nothing left");
        assert_eq!(self.caret(), 0, "the caret at the start");
    }

    /// A character typed: inserted at the caret, which moves past it, while the box has room
    /// (`AddChar` 1006a916 adds only below the limit, and only digits to a numeric box).
    /// Returns whether it went in.
    pub fn insert(&mut self, c: char) -> bool {
        let refused = c.is_control() || (self.numeric && !c.is_ascii_digit());
        if refused || self.length >= self.limit {
            return false;
        }
        let at = self.caret as usize;
        self.characters.copy_within(at..self.length as usize, at + 1);
        self.characters[at] = c;
        self.length += 1;
        self.caret += 1;
        assert!(self.length <= self.limit, "within the limit");
        assert_eq!(self.characters[self.caret as usize - 1], c, "before the caret");
        true
    }

    /// Backspace: the character before the caret goes (`BackSpaceChar` 1006ade0: nothing at the
    /// start). Returns whether one went.
    pub fn backspace(&mut self) -> bool {
        if self.caret == 0 {
            return false;
        }
        self.caret -= 1;
        let removed = self.delete();
        assert!(removed, "a character after the caret now");
        assert!(self.caret <= self.length);
        removed
    }

    /// Delete: the character after the caret goes (`DeleteChar` 1006bc35). Returns whether
    /// one went.
    pub fn delete(&mut self) -> bool {
        if self.caret >= self.length {
            return false;
        }
        let at = self.caret as usize;
        self.characters.copy_within(at + 1..self.length as usize, at);
        self.length -= 1;
        assert!(self.caret <= self.length, "the caret within the text");
        assert!(self.length < self.limit.max(1), "one fewer");
        true
    }

    /// The Left and Right keys: the caret moves a character (`DecrementCaretPos`
    /// 1006bbc7, `IncrementCaretPos` 1006cc71), not past either end.
    pub fn left(&mut self) {
        let was = self.caret;
        self.caret = self.caret.saturating_sub(1);
        assert!(self.caret <= was && was - self.caret <= 1, "a character at most");
        assert!(self.caret <= self.length, "within the text");
    }

    pub fn right(&mut self) {
        let was = self.caret;
        self.caret = (self.caret + 1).min(self.length);
        assert!(self.caret >= was && self.caret - was <= 1, "a character at most");
        assert!(self.caret <= self.length, "not past the end");
    }
}

#[cfg(test)]
mod tests;
