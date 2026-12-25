//! Tests of the scroll bars and sliders, on small lists and frames.

use super::{Bar, Part, SIDE, Scrolling, Slider, arrow_steps, wheel_lines};
use crate::controls::ListBox;
use crate::layout::Rectangle;

/// A list 200 pixels tall at (100, 50), 120 wide.
fn place() -> Rectangle {
    Rectangle { left: 100.0, top: 50.0, right: 220.0, bottom: 250.0 }
}

/// The bar takes the list's right 20 pixels with an arrow square at each end; the text keeps
/// the rest; the thumb sits at the travel's start at the top and its end at the bottom, and
/// moving it to a place gives back the line that put it there.
#[test]
fn the_bar_lays_out_and_maps_its_thumb() {
    let (text, bar) = Bar::of_list(place());
    assert_eq!(text.right, 200.0, "the text narrows by the bar");
    assert_eq!((bar.bar.left, bar.bar.right), (200.0, 220.0));
    assert_eq!((bar.up.top, bar.up.bottom), (50.0, 70.0));
    assert_eq!((bar.down.top, bar.down.bottom), (230.0, 250.0));
    assert_eq!((bar.track.top, bar.track.bottom), (70.0, 230.0));
    let mut list = ListBox::new(30, 10);
    assert!(list.scrolls());
    assert_eq!(list.range(), 20);
    assert_eq!(bar.thumb(&list).top, 70.0, "at the start");
    list.set_top(20);
    assert_eq!(bar.thumb(&list).top, 230.0 - SIDE, "at the end");
    list.set_top(10);
    let thumb = bar.thumb(&list);
    assert_eq!(thumb.top, 140.0, "halfway along 140 pixels of travel");
    assert_eq!(bar.top_for(&list, thumb.top), 10, "and back");
    assert_eq!(bar.top_for(&list, -500.0), 0, "clamped to the start");
    assert_eq!(bar.top_for(&list, 900.0), 20, "and to the end");
    assert_eq!(bar.part_at(&list, (210.0, 55.0)), Some(Part::Up));
    assert_eq!(bar.part_at(&list, (210.0, 245.0)), Some(Part::Down));
    assert_eq!(bar.part_at(&list, (210.0, 145.0)), Some(Part::Thumb));
    assert_eq!(bar.part_at(&list, (210.0, 80.0)), Some(Part::Track));
    assert_eq!(bar.part_at(&list, (150.0, 80.0)), None, "the text is not the bar");
    list.set_top(99);
    assert_eq!(list.top(), 20, "set_top stays within the range");
    assert!(!ListBox::new(4, 10).scrolls(), "a list that fits has no bar");
}

/// An arrow steps once when pressed, again at 500 ms, then every 100 ms, only while the mouse
/// stays on it; scrolling stops at the list's ends.
#[test]
fn arrows_repeat_while_held() {
    assert_eq!(arrow_steps(0), 1);
    assert_eq!(arrow_steps(499), 1);
    assert_eq!(arrow_steps(500), 2);
    assert_eq!(arrow_steps(599), 2);
    assert_eq!(arrow_steps(600), 3);
    let (_, bar) = Bar::of_list(place());
    let mut list = ListBox::new(30, 10);
    let mut scrolling = Scrolling::default();
    let down = (210.0, 240.0);
    assert!(scrolling.press((&bar, &mut list), down, 1000));
    assert_eq!(list.top(), 1, "a line at the press");
    scrolling.hold((&bar, &mut list), down, 1400);
    assert_eq!(list.top(), 1, "nothing before the delay");
    scrolling.hold((&bar, &mut list), down, 1700);
    assert_eq!(list.top(), 4, "the delay's step and two repeats");
    scrolling.hold((&bar, &mut list), (150.0, 100.0), 5000);
    assert_eq!(list.top(), 4, "off the arrow, no repeats");
    scrolling.hold((&bar, &mut list), down, 9000);
    assert_eq!(list.top(), 20, "the catch-up stops at the end");
    scrolling.release((&bar, &mut list), down);
    assert_eq!(scrolling.held(), None);
    assert!(!scrolling.press((&bar, &mut list), (150.0, 100.0), 0), "the text is not the bar");
}

/// A release on the track pages toward it (the page less one line), a release off the track
/// does nothing, and the thumb drags the list along.
#[test]
fn the_track_pages_and_the_thumb_drags() {
    let (_, bar) = Bar::of_list(place());
    let mut list = ListBox::new(30, 10);
    let mut scrolling = Scrolling::default();
    let below = (210.0, 200.0);
    assert!(scrolling.press((&bar, &mut list), below, 0));
    assert_eq!(scrolling.held(), Some(Part::Track));
    assert_eq!(list.top(), 0, "the track waits for the release");
    scrolling.release((&bar, &mut list), below);
    assert_eq!(list.top(), 9, "a page less a line");
    scrolling.press((&bar, &mut list), below, 0);
    scrolling.release((&bar, &mut list), (10.0, 10.0));
    assert_eq!(list.top(), 9, "released off the track");
    let above = (210.0, 75.0);
    scrolling.press((&bar, &mut list), above, 0);
    scrolling.release((&bar, &mut list), above);
    assert_eq!(list.top(), 0, "back up, clamped at the top");
    let thumb = bar.thumb(&list);
    let grip = (210.0, thumb.top + 5.0);
    assert!(scrolling.press((&bar, &mut list), grip, 0));
    assert_eq!(scrolling.held(), Some(Part::Thumb));
    scrolling.hold((&bar, &mut list), (300.0, 140.0 + 5.0), 10);
    assert_eq!(list.top(), 10, "the thumb's top follows the grip");
    scrolling.hold((&bar, &mut list), (210.0, 1000.0), 20);
    assert_eq!(list.top(), 20, "dragged to the end");
    scrolling.release((&bar, &mut list), (210.0, 1000.0));
    assert_eq!(list.top(), 20, "a drag's release does not page");
}

/// The wheel scrolls a line a poll: away from the person back, toward them on, whatever the
/// size of the turn.
#[test]
fn the_wheel_scrolls_a_line_a_poll() {
    assert_eq!(wheel_lines(1000), -1);
    assert_eq!(wheel_lines(40), -1);
    assert_eq!(wheel_lines(-3000), 1);
    assert_eq!(wheel_lines(0), 0);
    let mut list = ListBox::new(30, 10);
    list.scroll(wheel_lines(-1000));
    assert_eq!(list.top(), 1);
    list.scroll(wheel_lines(5000));
    list.scroll(wheel_lines(5000));
    assert_eq!(list.top(), 0, "not above the first line");
}

/// A slider maps its value to its thumb and back, clamps to its range, and pages toward a
/// click on its track.
#[test]
fn a_slider_moves_within_its_range() {
    let place = Rectangle { left: 0.0, top: 0.0, right: 120.0, bottom: 20.0 };
    let mut slider = Slider::new(0, 100, 100, 15);
    assert_eq!(slider.thumb(place).left, 100.0, "full at the end");
    assert_eq!(slider.value_at(place, 100.0), 100);
    assert_eq!(slider.value_at(place, 0.0), 0);
    assert_eq!(slider.value_at(place, 50.0), 50);
    assert!(slider.set(50));
    assert_eq!(slider.thumb(place).left, 50.0);
    assert!(!slider.set(50), "no change");
    assert!(slider.page_toward(place, 10.0));
    assert_eq!(slider.value(), 35, "a page down");
    assert!(slider.page_toward(place, 110.0));
    assert_eq!(slider.value(), 50, "and up");
    assert!(slider.set(500));
    assert_eq!(slider.value(), 100, "clamped");
    let side = Slider::new(150, 600, 200, 15);
    assert_eq!(side.value(), 200, "the side scroll's start");
    assert_eq!(Slider::new(4, 100, 0, 15).value(), 4, "a start below the range is raised");
}

/// A scroll bar's track is its control's background rhombus at the opacity its owner sets
/// (`UIControl` 10066f1c: black at 0.0). A text label's bar sets nothing, so the label's backing
/// shows through the track; the Civilization Builder's lists set white at 0.2
/// (`EECBUIListBox` 00665930), which lightens it by a fifth. Checks the track's lower middle,
/// away from the arrows and the thumb, on a mid grey frame, with an empty atlas.
#[test]
fn the_track_takes_its_owners_colour_and_opacity() {
    use super::{TRACK_BUILDER, TRACK_CLEAR, draw_bar};
    use crate::interface::{Frame, Picture};
    let place = Rectangle { left: 0.0, top: 0.0, right: 24.0, bottom: 100.0 };
    let (_, bar) = Bar::of_list(place);
    let list = ListBox::new(30, 10);
    let atlas = Picture { width: 0, height: 0, texels: &[] };
    // The track runs 20 to 80 and the thumb sits at its top at the list's start.
    let middle = |pixels: &[u32; 24 * 100]| pixels[70 * 24 + 14] & 0xff;
    let drawn = |track: (u32, f32)| {
        let mut pixels = [0x0080_8080u32; 24 * 100];
        draw_bar(&mut Frame::new(24, 100, &mut pixels), (&bar, &list), atlas, (None, track));
        middle(&pixels)
    };
    assert_eq!(drawn(TRACK_CLEAR), 0x80, "a clear track leaves the label's backing");
    let lit = drawn(TRACK_BUILDER);
    assert!((0x99..=0x9b).contains(&lit), "white at 0.2 over 0x80 is about 0x9a, got {lit:#x}");
    assert!((0x3f..=0x41).contains(&drawn((0, 0.5))), "a list's black at 0.5 halves it");
}
