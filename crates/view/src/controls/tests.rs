//! The controls' looks, drawn into small frames and checked at the pixels that tell the states
//! apart, and their input rules driven directly.

extern crate std;

use std::vec;
use std::vec::Vec;

use super::{
    CheckBox, ListBox, State, TextBox, Trigger, bevel, box_place, caret, caret_on, check_box_cell,
    check_radio, draw_box, radio_cell, radio_run,
};
use crate::interface::{Frame, Picture};
use crate::layout::Rectangle;

const DARK: u32 = 0x0059_6564;
const LIGHT: u32 = 0x00b0_c2c1;

fn rectangle(left: f32, top: f32, right: f32, bottom: f32) -> Rectangle {
    Rectangle { left, top, right, bottom }
}

/// A 120 × 60 atlas whose every 20-texel cell is one opaque colour, `0xff00_00CR` with the cell's
/// column in C and row in R, so a drawn pixel names the cell it came from.
fn atlas() -> Vec<u32> {
    let mut texels = vec![0u32; 120 * 60];
    for (at, texel) in texels.iter_mut().enumerate() {
        let (x, y) = (at % 120, at / 120);
        let (column, row) = (u32::try_from(x / 20).unwrap(), u32::try_from(y / 20).unwrap());
        *texel = 0xff00_0000 | column << 4 | row;
    }
    texels
}

/// The colour [`atlas`] gives cell (column, row).
fn of(column: u32, row: u32) -> u32 {
    column << 4 | row
}

/// A check box in each of its four looks, drawn unscaled into a 24 × 30 control with a 2-pixel
/// border: the picture sits inset by the border and centred down, from the cell for its state,
/// and nothing outside it is touched.
#[test]
fn a_check_box_draws_each_state_from_its_cell() {
    let texels = atlas();
    let picture = Picture { width: 120, height: 60, texels: &texels };
    let place = rectangle(0.0, 0.0, 24.0, 30.0);
    let expected = [((true, false), of(0, 0)), ((true, true), of(1, 0))];
    let more = [((false, false), of(2, 0)), ((false, true), of(3, 0))];
    for ((checked, pressed), colour) in expected.into_iter().chain(more) {
        let mut pixels = [0x00ab_cdefu32; 24 * 30];
        let mut frame = Frame::new(24, 30, &mut pixels);
        let region = check_box_cell(checked, pressed);
        let written = draw_box(&mut frame, place, (picture, region), (2, false));
        assert_eq!(written, 20 * 20, "one cell, unscaled");
        // Inset by the border (2) and centred in the 26 pixels left down: 3 more.
        assert_eq!(pixels[5 * 24 + 2], colour, "the top left of the picture");
        assert_eq!(pixels[24 * 24 + 21], colour, "its bottom right");
        assert_eq!(pixels[4 * 24 + 2], 0x00ab_cdef, "nothing above it");
        assert_eq!(pixels[5 * 24 + 22], 0x00ab_cdef, "nor right of it");
    }
}

/// Radio buttons come from their own cells, chosen ones on the atlas's first row; scaled, the
/// picture is as tall as the control within its border.
#[test]
fn a_radio_button_draws_each_state_scaled() {
    let texels = atlas();
    let picture = Picture { width: 120, height: 60, texels: &texels };
    let place = rectangle(0.0, 0.0, 40.0, 10.0);
    let looks = [
        ((true, false), of(4, 0)),
        ((true, true), of(5, 0)),
        ((false, false), of(0, 1)),
        ((false, true), of(1, 1)),
    ];
    for ((checked, pressed), colour) in looks {
        let mut pixels = [0u32; 40 * 10];
        let mut frame = Frame::new(40, 10, &mut pixels);
        let written =
            draw_box(&mut frame, place, (picture, radio_cell(checked, pressed)), (0, true));
        assert_eq!(written, 10 * 10, "a 10-pixel square: the control's height");
        assert_eq!(pixels[0], colour);
        assert_eq!(pixels[9 * 40 + 9], colour);
        assert_eq!(pixels[10], 0, "the caption's side is left alone");
    }
    assert_eq!(box_place(place, 1, true), rectangle(1.0, 1.0, 9.0, 9.0), "inside the border");
}

/// A button's bevel is raised at rest (light top and left, dark bottom and right) and sunken
/// while pressed; a pressed caption moves a pixel and takes the focused colour, as a focused
/// one does without moving.
#[test]
fn a_pressed_button_sinks() {
    let mut pixels = [0u32; 8 * 8];
    let place = rectangle(0.0, 0.0, 8.0, 8.0);
    let mut frame = Frame::new(8, 8, &mut pixels);
    let written = bevel(&mut frame, place, 2, (State::Normal.raised(), (DARK, LIGHT)));
    assert!(written > 0);
    assert_eq!(pixels[8 + 4], LIGHT, "raised: the top is light");
    assert_eq!(pixels[4 * 8 + 1], LIGHT, "and the left");
    assert_eq!(pixels[6 * 8 + 4], DARK, "the bottom dark");
    assert_eq!(pixels[3 * 8 + 3], 0, "the inside untouched");
    let mut frame = Frame::new(8, 8, &mut pixels);
    bevel(&mut frame, place, 2, (State::Pressed.raised(), (DARK, LIGHT)));
    assert_eq!(pixels[8 + 4], DARK, "pressed: the top is dark");
    assert_eq!(pixels[4 * 8 + 7], LIGHT, "and the right light");
    assert_eq!(State::Pressed.caption_offset(), 1.0);
    assert_eq!(State::Focused.caption_offset(), 0.0);
    assert!(State::Focused.highlighted() && State::Pressed.highlighted());
    assert!(!State::Normal.highlighted() && State::Focused.raised());
}

/// The caret is a one-pixel line as tall as asked, and blinks every half second.
#[test]
fn the_caret_draws_and_blinks() {
    let mut pixels = [0u32; 6 * 6];
    let mut frame = Frame::new(6, 6, &mut pixels);
    assert_eq!(caret(&mut frame, (2.0, 1.0, 4.0), 0x00ff_ffff), 4);
    assert_eq!(pixels[6 + 2], 0x00ff_ffff);
    assert_eq!(pixels[4 * 6 + 2], 0x00ff_ffff);
    assert_eq!(pixels[5 * 6 + 2], 0, "no lower than its height");
    assert_eq!(pixels[6 + 3], 0, "one pixel wide");
    assert!(caret_on(0) && caret_on(499) && !caret_on(500) && caret_on(1000));
}

/// A click toggles a check box both ways with its trigger; a disabled one does not change.
#[test]
fn a_click_toggles_a_check_box() {
    let mut box_ = CheckBox::default();
    assert_eq!(box_.toggle(), Some(Trigger::Checked));
    assert!(box_.checked);
    assert_eq!(box_.toggle(), Some(Trigger::Unchecked));
    assert!(!box_.checked);
    box_.disabled = true;
    assert_eq!(box_.toggle(), None, "disabled");
    assert!(!box_.checked, "and unchanged");
    assert_eq!(Trigger::Checked as u32, 1001);
}

/// Radio buttons are exclusive within their run of neighbours: choosing one clears the rest of
/// its run and leaves another run alone; choosing the chosen one again does nothing.
#[test]
fn radio_buttons_are_exclusive_in_their_run() {
    // Controls 0..6 of a form: a label, three radio buttons, a button, two radio buttons.
    let radios = [false, true, true, true, false, true, true];
    assert_eq!(radio_run(&radios, 2), (1, 4));
    assert_eq!(radio_run(&radios, 1), (1, 4));
    assert_eq!(radio_run(&radios, 6), (5, 7));
    let mut first = [true, false, false];
    let second = [true, false];
    assert_eq!(check_radio(&mut first, 2), Some(Trigger::Checked));
    assert_eq!(first, [false, false, true], "only the one clicked");
    assert_eq!(check_radio(&mut first, 2), None, "already chosen");
    assert_eq!(first, [false, false, true]);
    assert_eq!(second, [true, false], "the other run is untouched");
}

/// A list selects only lines it has, scrolls to keep the selection shown, stops at its ends,
/// maps a click to the line under it, and scrolls within its first and last pages.
#[test]
fn a_list_selects_within_its_bounds() {
    let mut list = ListBox::new(10, 4);
    assert_eq!(list.selected(), None);
    assert!(!list.select(10), "past the end");
    assert!(!list.up(), "nothing above nothing");
    assert!(list.down());
    assert_eq!(list.selected(), Some(0));
    for _ in 0..20 {
        list.down();
    }
    assert_eq!(list.selected(), Some(9), "stops at the last");
    assert_eq!(list.top(), 6, "scrolled so the last shows at the bottom");
    assert!(list.first());
    assert_eq!((list.top(), list.selected()), (0, Some(0)));
    assert!(list.last());
    assert_eq!(list.top(), 6);
    list.scroll(-100);
    assert_eq!(list.top(), 0, "not above the first page");
    list.scroll(100);
    assert_eq!(list.top(), 6, "nor below the last");
    assert_eq!(list.selected(), Some(9), "scrolling keeps the selection");
    assert_eq!(list.line_at(0.0, 18.0), Some(6));
    assert_eq!(list.line_at(3.0 * 18.0 + 17.0, 18.0), Some(9));
    assert_eq!(list.line_at(4.0 * 18.0, 18.0), None, "below the page");
    assert_eq!(list.line_at(-1.0, 18.0), None, "above the list");
    let short = ListBox::new(2, 4);
    assert_eq!(short.line_at(2.0 * 18.0, 18.0), None, "past the lines");
    assert!(ListBox::new(0, 4).line_at(0.0, 18.0).is_none(), "an empty list");
}

/// A text box inserts at the caret up to its limit, takes digits only when numeric, deletes
/// either side of the caret, and keeps the caret within the text.
#[test]
fn a_text_box_edits_within_its_limit() {
    let mut text = TextBox::new(4, false);
    for c in ['a', 'b', 'c', 'd', 'e'] {
        text.insert(c);
    }
    assert_eq!(text.text(), ['a', 'b', 'c', 'd'], "no more than the limit");
    assert_eq!(text.caret(), 4);
    text.left();
    text.left();
    assert!(text.backspace());
    assert_eq!(text.text(), ['a', 'c', 'd']);
    assert!(text.insert('x'));
    assert_eq!(text.text(), ['a', 'x', 'c', 'd'], "inserted at the caret");
    assert_eq!(text.caret(), 2);
    assert!(text.delete());
    assert_eq!(text.text(), ['a', 'x', 'd']);
    for _ in 0..10 {
        text.right();
    }
    assert_eq!(text.caret(), 3, "not past the end");
    assert!(!text.delete(), "nothing after the end");
    for _ in 0..10 {
        text.left();
    }
    assert!(!text.backspace(), "nothing before the start");
    assert!(!text.insert('\n'), "no control characters");
    let mut digits = TextBox::new(super::TEXT_CHARACTERS_MAX + 9, true);
    assert_eq!(digits.limit(), super::TEXT_CHARACTERS_MAX, "the buffer's size at most");
    assert!(!digits.insert('a') && digits.insert('7'));
    assert_eq!(digits.text(), ['7']);
    digits.set_limit(0);
    assert!(digits.text().is_empty() && digits.caret() == 0, "cut to the new limit");
}

/// Tab and Shift+Tab move the focus in form order, wrapping (`UIForm::Tab`, `ShiftTab`): a
/// hidden control and a label (not tabable) are passed over, a run of radio buttons is one stop
/// entered at its checked button and left as a whole, and a lone stop keeps the focus.
#[test]
fn tab_moves_the_focus_in_form_order() {
    use super::{Stop, first_stop, tab};
    let button = Stop { shown: true, tabable: true, ..Stop::default() };
    let label = Stop { shown: true, tabable: false, ..Stop::default() };
    let hidden = Stop { shown: false, ..button };
    let radio = Stop { radio: true, ..button };
    let chosen = Stop { checked: true, ..radio };
    // 0 label, 1 button, 2 hidden, 3..6 a run of radios with 4 checked, 6 a button.
    let form = [label, button, hidden, radio, chosen, radio, button];
    assert_eq!(first_stop(&form), Some(1), "the label is no stop");
    assert_eq!(tab(&form, 1, false), 4, "past the hidden one, into the run at its checked");
    assert_eq!(tab(&form, 4, false), 6, "the run is left as a whole");
    assert_eq!(tab(&form, 6, false), 1, "wraps past the label");
    assert_eq!(tab(&form, 1, true), 6, "Shift+Tab wraps backward");
    assert_eq!(tab(&form, 6, true), 4, "and enters the run at its checked button");
    assert_eq!(tab(&form, 4, true), 1, "then leaves it backward");
    let unchecked = [button, radio, radio, button];
    assert_eq!(tab(&unchecked, 0, false), 1, "a run with none checked is entered where met");
    let alone = [label, button, label];
    assert_eq!(tab(&alone, 1, false), 1, "a lone stop keeps the focus");
    assert_eq!(tab(&alone, 1, true), 1);
    assert_eq!(first_stop(&[label, label]), None, "a form of labels has no stop");
}

/// Deleting a line moves the selection as `UIListBox<UWideString>::DeleteLine` does: a
/// selection below the line moves up with it, the selected line hands the selection to the
/// line taking its place or, when last, to the line before; the scroll stays within the lines.
#[test]
fn deleting_a_line_keeps_the_selection_as_the_engine_does() {
    let mut list = ListBox::new(6, 3);
    assert!(list.select(4));
    assert!(list.delete_line(1), "a line above the selection");
    assert_eq!((list.count(), list.selected()), (5, Some(3)), "the selection moves up with it");
    assert!(list.delete_line(3), "the selected line");
    assert_eq!(list.selected(), Some(3), "the next line takes its place");
    assert!(list.delete_line(3), "the selected line, now the last");
    assert_eq!((list.count(), list.selected()), (3, Some(2)), "the line before");
    assert_eq!(list.top(), 0, "three lines fit, so the list is back at its top");
    assert!(!list.delete_line(3), "past the end");
    assert!(list.delete_line(0) && list.delete_line(0) && list.delete_line(0));
    assert_eq!((list.count(), list.selected()), (0, None), "an empty list selects nothing");
}

/// A control's black background at an opacity (`UIControl::SetBgOpacity` 1000c239) darkens what is
/// behind it by that share: half over white is mid grey, none leaves it, and the fill keeps to
/// its rectangle.
#[test]
fn a_blended_fill_darkens_by_its_opacity() {
    let mut pixels = [0x00ff_ffffu32; 4 * 4];
    let mut frame = Frame::new(4, 4, &mut pixels);
    let written = super::fill_blended(&mut frame, rectangle(0.0, 0.0, 2.0, 4.0), (0, 0.5));
    assert_eq!(written, 8, "two columns of four");
    assert!((0x7f..=0x80).contains(&(pixels[0] & 0xff)), "half way to black");
    assert_eq!(pixels[3], 0x00ff_ffff, "outside untouched");
    let mut frame = Frame::new(4, 4, &mut pixels);
    super::fill_blended(&mut frame, rectangle(2.0, 0.0, 4.0, 4.0), (0, 0.0));
    assert_eq!(pixels[3], 0x00ff_ffff, "no opacity changes nothing");
    let mut frame = Frame::new(4, 4, &mut pixels);
    super::fill_blended(&mut frame, rectangle(2.0, 0.0, 4.0, 4.0), (0, 1.0));
    assert_eq!(pixels[3], 0, "full opacity covers");
}
