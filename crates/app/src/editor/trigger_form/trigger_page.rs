//! The trigger screen's trigger page at the rectangles of its constructor
//! (`EESETSTrigger::EESETSTrigger` 00583705), one screen, as the original draws it.
//!
//! **The original [sure, read from the constructor; floats from `Empire Earth.exe`; strings
//! from `Language.dll`].** Besides the name every page has, the page shows **two conditions and
//! two effects at a time**, side by side, and scrolls them by one with arrow buttons
//! (`EESETSTrigger::UpdateControlsFromData` 0058654f: the shown indexes are `+0xa4` and `+0xa8`;
//! the left arrow shows while the first is not 0, the right one while it is below the count less
//! two, and the index goes back to 0 when it reaches the count less one). Along the page's foot:
//! the label "Trigger Statement" (0x76b8) at (0, 448), 149 by 19, and four buttons, 114 by 19,
//! 2 apart from x 180 (ids 0x9d8 to 0x9db), which remove the first and the second shown condition
//! and effect (`RemoveEntry` 00586a33), each captioned "Del" and the label's text (`%s %s`,
//! string 0x76be), the first of each hidden while it is the only entry. The statement: the labels
//! "If" (0x76b2) at (3, 496) and "Then" (0x76b3) at (3, 543), 39 by 19; over the condition row
//! the column labels "not" (0x76b4) at (45, 473) and (353, 473), 44 wide, and the entries' own
//! labels, 199 wide, at (103, 473) and (411, 473) reading "Condition" and the index (`%s %d`, the
//! string 0x765c and the number shown); over the effect row "Delay" (0x76b5) at (45, 521) and
//! (353, 521) and "Effect" (0x765d) with the index at (103, 521) and (411, 521). The arrows are
//! buttons 19 square at (3, 473) and (636, 473) for the conditions and (3, 521) and (636, 521)
//! for the effects (ids 0x9dc to 0x9df, whose handler `FUN_0056037b` steps the first shown index
//! back or on). A condition's row, at y 496: its "not" check box (0x9cc, 0x9cd) 21 by 19 at
//! x 56 and 364; its combo box (`FUN_005859ff`, 200 wide less a pixel, 19 high) at x 92 and 400;
//! and the combo box of the operator after it, 54 wide, at x 294 and 602, its lines "End"
//! (0x76bd), "And" (0x76b6) and "Or" (0x76b7) (`ShowOperator` 00586adf; choosing one of the last
//! entry's makes the next, `ChangeOperator` 00586437). An effect's row, at y 543: the delay's
//! edit box of four digits (0x9d2, 0x9d3), 44 wide, at x 45 and 353, then the same combo and
//! operator. The right-hand page: the name label at (329, 290) and its edit box, the
//! "Trigger Is On" check box (0x76b9, id 0x9e0) at (329, 342), 249 wide; "Conditions True For"
//! (0x76ba, 0x9e1) at (329, 367), ticked while the seconds are not 0 (`UpdateControlsFromData`
//! stores the box over the edit box's number, and 0 when the box is clear: `UpdateDataFromControls`
//! 005861df), with the edit box of the seconds (0x9e2) at (349, 389), 59 wide, and the label
//! "seconds" (0x76ab) at (411, 389), 99 wide, both enabled with the box (`ShowControls` 00586b5e);
//! "Looping" (0x76bb, 0x9e3) at (329, 418); "Include In Cinematic" (0x7bd5, 0x9e8) 5 to the right
//! of Looping's right edge, (583, 418), 249 wide, which the 800-wide screen cuts; and the
//! "Description" label (0x76a8) at (589, 290) over a multi-line edit box (0x963) at (589, 310),
//! 219 wide (to x 808) and 97 high, which the screen constructor (`EESETriggerScreen` 0056b75e)
//! makes and only this page shows.
//!
//! **The combo boxes' lists [sure for what is cited].** `FUN_00586097` fills the condition
//! boxes from the scenario manager's condition list (`FUN_005a3246`) and the effect boxes from
//! its effect list (`FUN_005a3599`), in the manager's order, and the constructor fills the
//! operator boxes with And (0x76b6) and Or (0x76b7) alone: `ShowOperator` 00586adf shows End
//! (0x76bd) as the text of a link of 0, selecting no line. The box drops a list under it
//! (`UIComboBox`), and choosing a line sets the entry (the operator's choice on the last entry
//! makes a new entry after it, `ChangeOperator` 00586437).
//!
//! **The port's [port].** The lists open as the other forms' combo boxes do
//! (`trigger_form::open_lines`), the first shown near the line held; the controls the screen
//! cuts at its right edge are drawn short. The text is the port's one line of an edit box.

use super::{
    Choice, Field, NAME_CHARACTERS, Press, Text, button, label, open_lines, rect, reference_lines,
    widget,
};
use crate::editor::panel::{Control, DESIGN, Side, Widget};
use crate::editor::triggers::{Change, Lists, Pool, Statement, latin};
use scenario::triggers as file;
use view::layout::Rectangle;

/// The height of a check box, a combo box, a button, an arrow and a short label.
const BOX: f32 = 19.0;
/// The y of the row of conditions and of effects, and of the headings over each.
const ROWS: [(f32, f32); 2] = [(496.0, 473.0), (543.0, 521.0)];
/// How far the second entry of a row lies from the first.
const SECOND: f32 = 308.0;
/// The statement's foot-line at the page's bottom: the label, the remove buttons' y.
const FOOT: f32 = 448.0;
/// The combo box's width: the wrapper's 200 less a pixel (`FUN_005859ff`).
const COMBO_WIDTH: f32 = 199.0;
/// How many entries of a statement show at once.
pub(super) const SHOWN: u32 = 2;

/// The entries shown on a statement: the first shown, held to what a count of `total` allows
/// (`UpdateControlsFromData`: the index returns to 0 when it reaches the count less one, and
/// the left arrow and right arrow keep it within the count less two).
pub(super) fn first_shown(first: u32, total: u32) -> u32 {
    let last = total.saturating_sub(SHOWN);
    let held = if first > last { 0 } else { first };
    assert!(held <= last, "the first shown within the entries");
    assert!(total == 0 || held < total, "an entry shown");
    held
}

/// The page's controls for trigger `at`, below its name.
pub(super) fn controls(lists: &Lists<'_>, at: usize, choice: &Choice, all: &mut Vec<Control>) {
    let Some(trigger) = lists.triggers.get(at) else { return };
    all.push(label(0.0, FOOT, "Trigger Statement"));
    let typed = |text: Text| choice.typing.as_ref().filter(|(t, _)| *t == text);
    // The flags and the seconds, at the right of the name.
    let check = |at: (f32, f32), caption: &str, field: Field, on: bool, width: f32| {
        let press = Press::Field(field, 1);
        widget(rect(at.0, at.1, width, BOX), caption, press, (Widget::CheckBox, on))
    };
    all.push(check((329.0, 342.0), "Trigger Is On", Field::Active, trigger.active != 0, 249.0));
    let held = trigger.hold_seconds;
    let flip = if held == 0 { 1 } else { -i32::try_from(held).unwrap_or(0) };
    let seconds = widget(
        rect(329.0, 367.0, 249.0, BOX),
        "Conditions True For",
        Press::Field(Field::HoldSeconds, flip),
        (Widget::CheckBox, held != 0),
    );
    all.push(seconds);
    let counted = typed(Text::Number(Field::HoldSeconds));
    let shown = counted.map_or_else(|| held.to_string(), |(_, t)| format!("{t}_"));
    if held != 0 {
        let press = Press::Type(Text::Number(Field::HoldSeconds));
        let box_rect = rect(349.0, 389.0, 59.0, BOX);
        all.push(widget(box_rect, &shown, press, (Widget::EditBox, counted.is_some())));
        all.push(label(411.0, 389.0, "seconds"));
    }
    all.push(widget(
        rect(329.0, 418.0, 249.0, BOX),
        "Looping",
        Press::Field(Field::Looping, 1),
        (Widget::CheckBox, trigger.looping != 0),
    ));
    let on = trigger.cinematic != 0;
    all.push(check((583.0, 418.0), "Include In Cinematic", Field::Cinematic, on, DESIGN.0 - 583.0));
    description(trigger.description, choice, all);
    let (ifs, thens) = (&lists.ifs[at], &lists.thens[at]);
    let opened = statement(lists, (at, Statement::If), choice, all).or(statement(
        lists,
        (at, Statement::Then),
        choice,
        all,
    ));
    // The open list is drawn last, over the entries below its box.
    if let (Some(open), Some(anchor)) = (choice.reference_open, opened) {
        let (side, row) = (open.side, open.row);
        let at = u32::try_from(at).unwrap_or(0);
        if let Some((lines, now)) = reference_lines(lists, (at, side, row), open.operator) {
            let change = if open.operator { Change::SetLink } else { Change::Set };
            let choose = |line| Press::Reference(side, row, change(line));
            open_lines(&lines, (Some(now), open.first), anchor, &choose, all);
        }
    }
    assert!(ifs.len() <= file::REFERENCE_COUNT_MAX as usize, "references the file keeps");
    assert!(thens.len() <= file::REFERENCE_COUNT_MAX as usize, "references the file keeps");
}

/// The Description label and its edit box, cut at the screen's right edge. The box has many
/// lines (0x963), so a description's line breaks break it as the story page's boxes do, and are
/// not drawn as characters.
fn description(text: &[u8], choice: &Choice, all: &mut Vec<Control>) {
    all.push(label(589.0, 290.0, "Description"));
    let typed = choice.typing.as_ref().filter(|(t, _)| *t == Text::Description);
    let now = typed.map_or_else(|| latin(text), |(_, typed)| format!("{typed}_"));
    let r = rect(589.0, 310.0, DESIGN.0 - 589.0, 97.0);
    let looks = (Widget::TextBox(0), typed.is_some());
    all.push(widget(r, &now, Press::Type(Text::Description), looks));
    assert!(r.right <= DESIGN.0, "cut at the screen's edge");
}

/// One statement's row: its label, headings, arrows, two entries and their remove buttons.
fn statement(
    lists: &Lists<'_>,
    (at, side): (usize, Statement),
    choice: &Choice,
    all: &mut Vec<Control>,
) -> Option<Rectangle> {
    let mut opened = None;
    let s = usize::from(side == Statement::Then);
    let (row_y, head_y) = ROWS[s];
    let total = u32::try_from(if s == 0 { lists.ifs[at].len() } else { lists.thens[at].len() })
        .unwrap_or(u32::MAX);
    let first = first_shown(choice.statement_first[s], total);
    let (noun, column) = if s == 0 { ("Condition", "not") } else { ("Effect", "Delay") };
    all.push(label(3.0, row_y, if s == 0 { "If" } else { "Then" }));
    // The arrows, hidden while there is nothing to scroll to.
    let arrow = |x: f32, text: &str, delta: i32| {
        button(rect(x, head_y, BOX, BOX), text, Press::StatementScroll(side, delta), false)
    };
    if first > 0 {
        all.push(arrow(3.0, "<", -1));
    }
    if first + SHOWN < total {
        all.push(arrow(636.0, ">", 1));
    }
    for column_at in 0..SHOWN {
        let row = first + column_at;
        if row >= total {
            break;
        }
        #[allow(clippy::cast_precision_loss, reason = "two columns")]
        let shift = column_at as f32 * SECOND;
        // "not" is centred over its box and the entry's name over its combo box; "Delay" is not.
        let mut heading = label(45.0 + shift, head_y, column);
        heading.rect = rect(45.0 + shift, head_y, 44.0, BOX);
        heading.side = if s == 0 { Side::Middle } else { Side::Left };
        all.push(heading);
        let mut entry_name = label(103.0 + shift, head_y, &format!("{noun} {row}"));
        entry_name.rect = rect(103.0 + shift, head_y, 199.0, BOX);
        all.push(entry_name);
        opened = opened.or(entry(lists, (at, side, row), (choice, shift), all));
        // The remove button, hidden while it is the only entry (`UpdateControlsFromData`).
        if total > 1 || row > 0 {
            #[allow(clippy::cast_precision_loss, reason = "four buttons")]
            let x = 180.0 + (s as f32 * 2.0 + column_at as f32) * 116.0;
            let press = Press::Reference(side, row, Change::Remove);
            all.push(button(rect(x, FOOT, 114.0, BOX), &format!("Del {noun} {row}"), press, false));
        }
    }
    assert!(first <= total, "a first within the statement");
    opened
}

/// One entry: the "not" box or the delay, the combo box and the operator.
fn entry(
    lists: &Lists<'_>,
    (at, side, row): (usize, Statement, u32),
    (choice, shift): (&Choice, f32),
    all: &mut Vec<Control>,
) -> Option<Rectangle> {
    let (row_y, _) = ROWS[usize::from(side == Statement::Then)];
    let press = |change| Press::Reference(side, row, change);
    let open = choice.reference_open.filter(|o| o.side == side && o.row == row);
    let (link, name, total) = match side {
        Statement::If => {
            let r = lists.ifs[at][row as usize];
            let box_at = rect(56.0 + shift, row_y, 21.0, BOX);
            all.push(widget(box_at, "", press(Change::Not), (Widget::CheckBox, r.not != 0)));
            (r.link, lists.listed_name(Pool::Condition, r.condition), lists.ifs[at].len())
        }
        Statement::Then => {
            let r = lists.thens[at][row as usize];
            let typed = choice.typing.as_ref().filter(|(t, _)| *t == Text::Delay(row));
            let typed = typed.map(|(_, t)| t.as_str());
            all.push(delay_box(r.delay_seconds, (row, shift, row_y), typed));
            (r.link, lists.listed_name(Pool::Effect, r.effect), lists.thens[at].len())
        }
    };
    let shown: String = latin(name.as_bytes()).chars().take(NAME_CHARACTERS).collect();
    let combo = rect(92.0 + shift, row_y, COMBO_WIDTH, BOX);
    let open_pick = open.is_some_and(|o| !o.operator);
    let drop = Press::OpenReference(side, row, false);
    all.push(widget(combo, &shown, drop, (Widget::ComboBox, open_pick)));
    let text = ["End", "And", "Or"].get(link as usize).copied().unwrap_or("?");
    let last = row as usize + 1 == total;
    let link_at = rect(294.0 + shift, row_y, 54.0, BOX);
    let open_link = open.is_some_and(|o| o.operator);
    let drop = Press::OpenReference(side, row, true);
    all.push(widget(link_at, text, drop, (Widget::ComboBox, open_link)));
    assert!(row_y + BOX <= DESIGN.1, "on the design");
    assert!(!last || row as usize + 1 == total, "the last entry ends the statement");
    open.map(|o| if o.operator { link_at } else { combo })
}

/// The delay's edit box (four digits), showing `typed` while it is being typed.
fn delay_box(seconds: u32, (row, shift, y): (u32, f32, f32), typed: Option<&str>) -> Control {
    let now = typed.map_or_else(|| seconds.to_string(), |t| format!("{t}_"));
    let press = Press::Type(Text::Delay(row));
    widget(rect(45.0 + shift, y, 44.0, BOX), &now, press, (Widget::EditBox, typed.is_some()))
}

#[cfg(test)]
mod tests {
    use super::{BOX, COMBO_WIDTH, ROWS, SECOND, controls, first_shown, reference_lines};
    use crate::editor::panel::{Action, Control, Widget};
    use crate::editor::trigger_form::{Choice, Press, ReferenceOpen, Text};
    use crate::editor::triggers::{Change, Lists, Pool, Statement, empty_chunk};
    use scenario::triggers as file;

    /// A trigger with `count` references on each side, 5 seconds to hold and the flags set.
    fn drawn(count: usize, choice: &Choice) -> Vec<Control> {
        let chunk = empty_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        assert!(lists.add(Pool::Trigger, b"t"), "a trigger");
        lists.triggers[0].hold_seconds = 5;
        lists.triggers[0].cinematic = 1;
        for _ in 1..count {
            assert!(lists.add_reference(0, Statement::If), "a condition");
            assert!(lists.add_reference(0, Statement::Then), "an effect");
        }
        let mut all = Vec::new();
        controls(&lists, 0, choice, &mut all);
        all
    }

    fn of<'a>(all: &'a [Control], caption: &str) -> &'a Control {
        all.iter().find(|c| c.text == caption).unwrap_or_else(|| panic!("{caption}"))
    }

    fn at(c: &Control) -> (f32, f32, f32, f32) {
        (c.rect.left, c.rect.top, c.rect.right, c.rect.bottom)
    }

    /// The right half of the page is the constructor's (00583705): "Trigger Is On" at (329, 342),
    /// "Conditions True For" at (329, 367) with its edit box (349, 389) 59 wide and "seconds" at
    /// (411, 389), Looping at (329, 418) and Include In Cinematic at (583, 418) cut at the
    /// screen's 800, the Description box at (589, 310) 97 high, and the label "Trigger
    /// Statement" at (0, 448). The description's box has lines, so its line breaks break it.
    #[test]
    fn the_trigger_page_keeps_the_constructors_rectangles() {
        let all = drawn(2, &Choice::default());
        assert_eq!(at(of(&all, "Trigger Is On")), (329.0, 342.0, 578.0, 361.0));
        assert_eq!(at(of(&all, "Conditions True For")), (329.0, 367.0, 578.0, 386.0));
        assert_eq!(at(of(&all, "5")), (349.0, 389.0, 408.0, 408.0), "the seconds");
        assert_eq!((of(&all, "seconds").rect.left, of(&all, "seconds").rect.top), (411.0, 389.0));
        assert_eq!(at(of(&all, "Looping")), (329.0, 418.0, 578.0, 437.0));
        assert_eq!(at(of(&all, "Include In Cinematic")), (583.0, 418.0, 800.0, 437.0));
        let description =
            all.iter().find(|c| c.action == Some(Action::Trigger(Press::Type(Text::Description))));
        assert_eq!(at(description.unwrap()), (589.0, 310.0, 800.0, 407.0));
        assert_eq!(description.unwrap().widget, Widget::TextBox(0), "lines, not one");
        assert_eq!(
            (of(&all, "Trigger Statement").rect.left, of(&all, "Trigger Statement").rect.top),
            (0.0, 448.0)
        );
    }

    /// The statement shows two entries a side (`UpdateControlsFromData` 0058654f): the "not"
    /// boxes at x 56 and 364, the combo boxes at 92 and 400 (199 by 19) and the operators at 294
    /// and 602 (54 wide) on the row y 496, and the delays at 45 and 353 and the same combos and
    /// operators on y 543; the four remove buttons at x 180 to 528, 116 apart, y 448.
    #[test]
    fn the_statement_shows_two_entries_a_side_at_the_constructors_rectangles() {
        let all = drawn(2, &Choice::default());
        let press = |p: Press| {
            all.iter().filter(|c| c.action == Some(Action::Trigger(p))).collect::<Vec<_>>()
        };
        let nots = press(Press::Reference(Statement::If, 0, Change::Not));
        assert_eq!(at(nots[0]), (56.0, 496.0, 77.0, 515.0));
        let nots = press(Press::Reference(Statement::If, 1, Change::Not));
        assert_eq!(at(nots[0]), (364.0, 496.0, 385.0, 515.0));
        let combo = press(Press::OpenReference(Statement::Then, 1, false));
        assert_eq!(at(combo[0]), (400.0, 543.0, 599.0, 562.0));
        let delay = press(Press::Type(Text::Delay(0)));
        assert_eq!(at(delay[0]), (45.0, 543.0, 89.0, 562.0));
        let removes: Vec<f32> =
            all.iter().filter(|c| c.text.starts_with("Del ")).map(|c| c.rect.left).collect();
        assert_eq!(removes, [180.0, 296.0, 412.0, 528.0]);
        assert!(
            all.iter()
                .filter(|c| c.text.starts_with("Del "))
                .all(|c| c.rect.top == 448.0 && c.rect.right - c.rect.left == 114.0)
        );
        assert_eq!(of(&all, "Condition 0").rect.left, 103.0);
        assert_eq!(of(&all, "Effect 1").rect.left, 411.0);
        assert_eq!(of(&all, "Effect 1").rect.top, 521.0);
        // Two entries leave nothing to scroll to: no arrows.
        assert!(press(Press::StatementScroll(Statement::If, 1)).is_empty());
        assert!(press(Press::StatementScroll(Statement::If, -1)).is_empty());
    }

    /// With three entries the right arrow shows at (636, 473) (conditions) and (636, 521)
    /// (effects), and once scrolled the left arrow at (3, 473); the operator of the last entry
    /// adds one, the others step.
    #[test]
    fn the_arrows_scroll_a_statement_of_three_by_one() {
        let all = drawn(3, &Choice::default());
        let right: Vec<_> = all.iter().filter(|c| c.text == ">").map(at).collect();
        assert_eq!(right, [(636.0, 473.0, 655.0, 492.0), (636.0, 521.0, 655.0, 540.0)]);
        assert!(!all.iter().any(|c| c.text == "<"), "nothing before the first");
        let scrolled = Choice { statement_first: [1, 0], ..Choice::default() };
        let all = drawn(3, &scrolled);
        let left: Vec<_> = all.iter().filter(|c| c.text == "<").map(at).collect();
        assert_eq!(left, [(3.0, 473.0, 22.0, 492.0)]);
        assert_eq!(of(&all, "Condition 1").rect.left, 103.0, "the entry shown first");
        assert_eq!(of(&all, "Condition 2").rect.left, 411.0);
        let operator = |row| Press::OpenReference(Statement::If, row, true);
        let last = all.iter().find(|c| c.action == Some(Action::Trigger(operator(2))));
        assert!(last.is_some(), "the last entry's operator is a combo box too");
        assert_eq!((BOX, COMBO_WIDTH, SECOND), (19.0, 199.0, 308.0));
    }

    /// A statement's combo box opens a list of every condition (or effect) the scenario lists,
    /// the built-in ones first, and its operator box the three links; choosing a line sets the
    /// entry, and And on the last entry makes a next one.
    #[test]
    fn a_statement_combo_box_opens_its_list_and_a_choice_sets_the_entry() {
        let chunk = empty_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        assert!(lists.add(Pool::Trigger, b"t"), "a trigger");
        assert!(lists.add(Pool::Condition, b"c"), "a condition to refer to");
        let (side, count) =
            (Statement::If, lists.count(Pool::Condition) + Pool::Condition.built_in());
        let (lines, now) = reference_lines(&lists, (0, side, 0), false).unwrap();
        assert_eq!(u32::try_from(lines.len()).unwrap(), count, "every condition");
        assert_eq!(lines[0].1, "<NONE>", "the built-in first");
        assert!(now < count, "the entry's line is lit");
        let (links, held) = reference_lines(&lists, (0, side, 0), true).unwrap();
        let names: Vec<&str> = links.iter().map(|l| l.1.as_str()).collect();
        assert_eq!(names, ["And", "Or"], "End is only the text shown for no line");
        assert_eq!(held, 0, "a new trigger ends its statement");
        // The open list is drawn under the box, one line a row.
        let choice = Choice {
            reference_open: Some(ReferenceOpen { side, row: 0, operator: false, first: 0 }),
            ..Choice::default()
        };
        let mut all = Vec::new();
        controls(&lists, 0, &choice, &mut all);
        let chosen = all.iter().filter(|c| {
            matches!(c.action, Some(Action::Trigger(Press::Reference(_, 0, Change::Set(_)))))
        });
        assert!(chosen.count() >= 1, "the lines of the list");
        // Choosing And on the last entry makes the next entry, which ends the statement.
        assert!(lists.change_reference((0, side, 0), Change::SetLink(file::LINK_AND)));
        assert_eq!(lists.ifs[0].len(), 2, "a second condition");
        assert_eq!(lists.ifs[0][0].link, file::LINK_AND);
        assert_eq!(lists.ifs[0][1].link, file::LINK_END);
        assert_eq!(lists.ifs[0][1].condition, 0, "a zeroed reference (`FUN_005b9bbe`)");
        assert!(!lists.change_reference((0, side, 0), Change::SetLink(file::LINK_AND)), "same");
        assert!(lists.change_reference((0, side, 0), Change::SetLink(file::LINK_OR)));
        assert_eq!(lists.ifs[0].len(), 2, "no entry made on one that is not the last");
        assert!(lists.change_reference((0, side, 1), Change::Set(1)), "the entry refers to line 1");
        assert!(!lists.change_reference((0, side, 1), Change::Set(1000)), "no such line");
    }

    /// Choosing the operator of the second entry shown scrolls the statement on by one
    /// (`ChangeOperator` 00586437, ids 0x9d1 and 0x9d7), the first entry's does not.
    #[test]
    fn the_second_operator_chosen_scrolls_the_statement_on() {
        use crate::editor::Editing;
        let Some((mut editing, _)) = crate::editor::tests::waterloo("triggers") else { return };
        let techs = crate::editor::combos::TechLists::default();
        let mut choice = Choice::default();
        assert!(editing.press_trigger(Press::New, &mut choice, &techs), "a trigger");
        let _: &Editing = &editing;
        let press = |editing: &mut Editing, choice: &mut Choice, row, link| {
            let p = Press::Reference(Statement::If, row, Change::SetLink(link));
            editing.press_trigger(p, choice, &techs)
        };
        assert!(press(&mut editing, &mut choice, 0, file::LINK_AND), "a second condition made");
        assert_eq!(choice.statement_first, [0, 0], "the first entry's operator scrolls nothing");
        assert!(press(&mut editing, &mut choice, 1, file::LINK_OR), "a third condition made");
        assert_eq!(choice.statement_first, [1, 0], "the second shown entry's turns it on");
    }

    /// Removing the last entry of a scrolled statement turns it back by one (`RemoveEntry`
    /// 00586a33: the first shown less one when the entries left are one past it).
    #[test]
    fn removing_the_last_entry_scrolls_the_statement_back() {
        let Some((mut editing, _)) = crate::editor::tests::waterloo("triggers") else { return };
        let techs = crate::editor::combos::TechLists::default();
        let mut choice = Choice::default();
        assert!(editing.press_trigger(Press::New, &mut choice, &techs), "a trigger");
        let link = |row, link| Press::Reference(Statement::If, row, Change::SetLink(link));
        for (row, kind) in [(0, file::LINK_AND), (1, file::LINK_AND), (2, file::LINK_AND)] {
            assert!(editing.press_trigger(link(row, kind), &mut choice, &techs));
        }
        // Four conditions; the statement shows the pair from the second on after those choices.
        choice.statement_first = [2, 0];
        let remove = Press::Reference(Statement::If, 3, Change::Remove);
        assert!(editing.press_trigger(remove, &mut choice, &techs), "the last removed");
        assert_eq!(
            choice.statement_first,
            [1, 0],
            "back one: three entries, first 1 shows 1 and 2"
        );
        let remove = Press::Reference(Statement::If, 2, Change::Remove);
        assert!(editing.press_trigger(remove, &mut choice, &techs), "another removed");
        assert_eq!(choice.statement_first, [0, 0], "two entries left, first 1 less one");
    }

    /// A typed delay is held to four digits and marks its trigger for re-encoding.
    #[test]
    fn a_delay_typed_is_held_to_four_digits() {
        let chunk = empty_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        assert!(lists.add(Pool::Trigger, b"t"), "a trigger");
        assert!(lists.set_delay((0, 0), "12"), "typed");
        assert_eq!(lists.thens[0][0].delay_seconds, 12);
        assert!(lists.set_delay((0, 0), "123456"), "held");
        assert_eq!(lists.thens[0][0].delay_seconds, 9999);
        assert!(!lists.set_delay((0, 0), "x"), "no number");
        assert!(!lists.set_delay((0, 3), "5"), "no such entry");
    }

    /// The scroll rules are `UpdateControlsFromData`'s (0058654f): the first shown returns to
    /// 0 when it reaches the count less one, and the right arrow shows below the count less two.
    #[test]
    fn the_first_shown_stays_within_the_entries() {
        assert_eq!(first_shown(0, 0), 0, "no entries");
        assert_eq!(first_shown(3, 1), 0, "one entry");
        assert_eq!(first_shown(1, 3), 1, "the last pair of three");
        assert_eq!(first_shown(2, 3), 0, "one past the last pair goes back");
        assert_eq!(first_shown(1, 2), 0, "a pair of two");
    }

    /// The statement's rows and columns are the constructor's floats: 496 and 543 for the
    /// rows, 473 and 521 for the headings, 308 from the first entry to the second (353 less 45,
    /// 364 less 56, 400 less 92, 602 less 294) and the combo's 199 (`FUN_005859ff`: 200 less
    /// the 1 of `_DAT_008254dc`).
    #[test]
    fn the_statement_keeps_the_constructors_rows() {
        assert_eq!(ROWS, [(496.0, 473.0), (543.0, 521.0)]);
        assert_eq!(SECOND, 353.0 - 45.0);
        assert_eq!(SECOND, 364.0 - 56.0);
        assert_eq!(SECOND, 400.0 - 92.0);
        assert_eq!(SECOND, 602.0 - 294.0);
        assert_eq!((COMBO_WIDTH, BOX), (199.0, 19.0));
    }

    /// A statement of one entry shows nothing of a second (`FUN_00585fe4` and `FUN_0058602f`
    /// hide the second row's six controls while the count is 1): no second "not" box, combo
    /// box, operator, heading or remove button, and the first's remove button is hidden too.
    #[test]
    fn a_statement_of_one_entry_hides_its_second_row() {
        let all = drawn(1, &Choice::default());
        let second: Vec<_> = all
            .iter()
            .filter(|c| {
                c.rect.left >= 300.0
                    && c.rect.top >= 473.0
                    && c.rect.top < 600.0
                    && c.rect.left < 589.0 + 1.0
                    && c.rect.left > 340.0
            })
            .collect();
        assert!(second.is_empty(), "nothing at the second column: {}", second.len());
        assert!(!all.iter().any(|c| c.text.starts_with("Del ")), "the only entry has no remove");
        assert!(all.iter().any(|c| c.text == "Condition 0"), "the first shows");
    }
}
