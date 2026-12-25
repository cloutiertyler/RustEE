//! The builder's two lists and its name boxes, without the game's data: the selection stays
//! off the heading rows (`EECBUIListBox::ChangeSelectionIndex` 00665ba2), a rebuilt list keeps
//! its place where it still holds, and typing into a name obeys the box's limit and caret
//! (`AddChar` 1006a916, `BackSpaceChar` 1006ade0, `DeleteChar` 1006bc35).

use super::*;
use platform::Event;

/// Headings at 0 and 3, bonuses at 1, 2 and 4.
fn lines() -> Vec<Line> {
    vec![
        Line::Heading { category: 0 },
        Line::Bonus { code: 10 },
        Line::Bonus { code: 11 },
        Line::Heading { category: 1 },
        Line::Bonus { code: 12 },
    ]
}

fn list_over(lines: &[Line]) -> ListBox {
    ListBox::new(u32::try_from(lines.len()).unwrap(), 3)
}

fn key(code: platform::Key) -> Event {
    Event::KeyDown(code)
}

/// Moving down from a heading lands on the next bonus, and moving up on the one before; a
/// heading with no bonus beyond it falls back the other way.
#[test]
fn settle_moves_off_headings_in_the_direction_of_travel() {
    let lines = lines();
    let mut list = list_over(&lines);
    settle(&mut list, &lines, 3, true);
    assert_eq!(list.selected(), Some(4), "down from the second heading");
    settle(&mut list, &lines, 3, false);
    assert_eq!(list.selected(), Some(2), "up from the second heading");
    settle(&mut list, &lines, 0, false);
    assert_eq!(list.selected(), Some(1), "up from the first heading has nothing before: forward");
    let tail = [Line::Bonus { code: 1 }, Line::Heading { category: 0 }];
    let mut list = list_over(&tail);
    settle(&mut list, &tail, 1, true);
    assert_eq!(list.selected(), Some(0), "nothing after the last heading: back");
}

/// A list of headings only has no bonus to select, so nothing is selected and nothing panics.
#[test]
fn settle_selects_nothing_when_there_is_no_bonus() {
    let headings = [Line::Heading { category: 0 }, Line::Heading { category: 1 }];
    let mut list = list_over(&headings);
    settle(&mut list, &headings, 0, true);
    settle(&mut list, &headings, 5, false);
    assert_eq!(list.selected(), None);
    let mut empty = ListBox::new(0, 3);
    settle(&mut empty, &[], 0, true);
    assert_eq!(empty.selected(), None);
}

/// Down with nothing selected takes the first bonus; Down and Up then walk the bonuses over
/// the headings and stop at the ends rather than leaving the list.
#[test]
fn up_and_down_walk_the_bonuses() {
    let lines = lines();
    let mut list = list_over(&lines);
    bonus_keys(&mut list, &lines, &[key(platform::KEY_DOWN)]);
    assert_eq!(list.selected(), Some(1), "the first bonus");
    bonus_keys(&mut list, &lines, &[key(platform::KEY_DOWN), key(platform::KEY_DOWN)]);
    assert_eq!(list.selected(), Some(4), "over the second heading");
    bonus_keys(&mut list, &lines, &[key(platform::KEY_DOWN)]);
    assert_eq!(list.selected(), Some(4), "the end holds");
    bonus_keys(&mut list, &lines, &[key(platform::KEY_UP)]);
    assert_eq!(list.selected(), Some(2), "back over the heading");
    bonus_keys(&mut list, &lines, &[key(platform::KEY_UP), key(platform::KEY_UP)]);
    assert_eq!(list.selected(), Some(1), "the first bonus holds at the top");
    bonus_keys(&mut list, &lines, &[Event::Text('x'), key(platform::KEY_LEFT)]);
    assert_eq!(list.selected(), Some(1), "other events change nothing");
}

/// A rebuilt list has a line for a line, keeps the page and scroll, and clamps a selection
/// that the new lines no longer reach; an empty rebuild keeps no selection.
#[test]
fn a_rebuilt_list_keeps_its_place_where_it_holds() {
    let lines = lines();
    let mut old = list_over(&lines);
    old.select(4);
    let same = rebuilt(&old, &lines);
    assert_eq!((same.count(), same.page(), same.top(), same.selected()), (5, 3, 2, Some(4)));
    let shorter = rebuilt(&old, &lines[..2]);
    assert_eq!((shorter.count(), shorter.selected()), (2, Some(1)), "clamped to the last line");
    let empty = rebuilt(&old, &[]);
    assert_eq!((empty.count(), empty.selected(), empty.top()), (0, None, 0));
}

/// Characters go in at the caret and stop at the limit; Backspace and Delete take the
/// character before and after the caret, Left and Right move it, none past either end.
#[test]
fn typing_edits_at_the_caret_within_the_limit() {
    let mut typing = TextBox::new(5, false);
    let text = |t: &TextBox| t.text().iter().collect::<String>();
    type_into(&mut typing, &[Event::Text('a'), Event::Text('b'), Event::Text('c')]);
    assert_eq!((text(&typing), typing.caret()), ("abc".to_string(), 3));
    type_into(&mut typing, &[key(platform::KEY_LEFT), Event::Text('X')]);
    assert_eq!(text(&typing), "abXc", "inserted before the c");
    type_into(&mut typing, &[Event::Text('Y'), Event::Text('Z')]);
    assert_eq!(text(&typing), "abXYc", "the fifth fills it; the sixth is refused");
    type_into(&mut typing, &[Event::KeyRepeat(platform::KEY_BACKSPACE)]);
    assert_eq!(text(&typing), "abXc", "a held key repeats");
    type_into(&mut typing, &[key(platform::KEY_DELETE), key(platform::KEY_DELETE)]);
    assert_eq!(text(&typing), "abX", "delete at the end takes nothing");
    let left = [key(platform::KEY_LEFT); 6];
    type_into(&mut typing, &left);
    assert_eq!(typing.caret(), 0, "not past the start");
    type_into(&mut typing, &[key(platform::KEY_BACKSPACE)]);
    assert_eq!(text(&typing), "abX", "backspace at the start takes nothing");
    let right = [key(platform::KEY_RIGHT); 6];
    type_into(&mut typing, &right);
    assert_eq!(typing.caret(), 3, "not past the end");
}
