//! The record list and its buttons (`EESETriggerScreen::EESETriggerScreen` 0056b75e): the list
//! box at (4, 312) to (303, 416); New, Duplicate and Delete under it (0x7d5 to 0x7d7, strings
//! 0x7660 to 0x7662); and, two to its right at x 305 from y 312 down, each a pixel under the
//! last, the buttons that sort by name (0x7dd), move the record up (0x7d8) and down (0x7d9) and
//! the check box that shows the records' ids (0x7de) **[sure]**.
//!
//! The list shows every record of the page, but of the conditions only the author's own
//! ([`Lists::listed`]). A page shown with no record selected selects its last one, and one whose
//! selection is past its end too (`ShowTab` 0056cb0e); New and Duplicate select the record made,
//! Sort the first; Delete keeps the line, or takes the last (`DeleteEntry` 0056c9c2); each brings
//! the line selected into view **[sure]**. With no record Duplicate and Delete are disabled
//! (`ShowSelection` 0056cca4), which the port shows by leaving them out of the press
//! **[port]**. The two buttons that scroll the list are the port's, for the list box's bar
//! **[port]**.

use super::{Choice, LIST_AT, LIST_ROWS, NEW_TOP, Press, button, clip, label, rect};
use crate::editor::Editing;
use crate::editor::panel::{Control, Widget};
use crate::editor::triggers::{Lists, Pool};

/// The height of the list's rows in the original's rectangle.
const ROW_HEIGHT: f32 = 17.0;
/// The side buttons' left (`_DAT_0082dd1c`) and the port's size for them, whose bitmaps are the
/// interface's own: they end before the Name box at x 329.
const SIDE_LEFT: f32 = 305.0;
const SIDE: (f32, f32) = (22.0, 18.0);

/// The list and its buttons.
pub(super) fn controls(lists: &Lists<'_>, choice: &Choice, all: &mut Vec<Control>) {
    let pool = choice.pool();
    let count = lists.listed(pool);
    let first = choice.first[pool.slot()].min(count.saturating_sub(1));
    let (left, top, right, bottom) = LIST_AT;
    let bar = if count > LIST_ROWS { super::BAR } else { 0.0 };
    for row in 0..LIST_ROWS.min(count.saturating_sub(first)) {
        let at = first + row;
        #[allow(clippy::cast_precision_loss, reason = "a short list")]
        let r = rect(left, top + row as f32 * ROW_HEIGHT, right - left - bar, ROW_HEIGHT);
        let name = clip(&lists.listed_name(pool, at + pool.built_in()));
        let picked = choice.picked[pool.slot()].min(count.saturating_sub(1)) == at;
        let mut line = button(r, &name, Press::Pick(at), picked);
        line.widget = Widget::Line;
        all.push(line);
    }
    let side = |row: f32| rect(SIDE_LEFT, top + row * (SIDE.1 + 1.0), SIDE.0, SIDE.1);
    all.push(button(side(0.0), "A", Press::Sort, false));
    all.push(button(side(1.0), "^", Press::Priority(-1), false));
    all.push(button(side(2.0), "v", Press::Priority(1), false));
    let ids = lists.summary.flag_236 != 0;
    let mut check = button(side(3.0), "", Press::ShowIds, ids);
    check.widget = Widget::CheckBox;
    all.push(check);
    if bar > 0.0 {
        let half = (bottom - top) / 2.0;
        for (caption, y, by) in [("^", top, -1), ("v", top + half, 1)] {
            let mut scroll =
                button(rect(right - bar, y, bar, half), caption, Press::Scroll(by), false);
            scroll.widget = Widget::Line;
            all.push(scroll);
        }
    }
    all.push(label(SIDE_LEFT, NEW_TOP, &count.to_string()));
    for (at, (caption, press)) in
        [("New", Press::New), ("Duplicate", Press::Duplicate), ("Delete", Press::Delete)]
            .into_iter()
            .enumerate()
    {
        #[allow(clippy::cast_precision_loss, reason = "three buttons")]
        let x = left + at as f32 * 100.0;
        all.push(button(rect(x, NEW_TOP, 99.0, 19.0), caption, press, false));
    }
    assert!(first <= count, "a first row of the list");
    assert!(side(3.0).bottom < NEW_TOP, "beside the list");
}

/// Turns the list so the record selected is in view.
pub(super) fn reveal(choice: &mut Choice, count: u32) {
    let page = choice.pool().slot();
    choice.picked[page] = choice.picked[page].min(count.saturating_sub(1));
    choice.selected[page] = count > 0;
    let (picked, first) = (choice.picked[page], choice.first[page]);
    if picked < first || picked >= first + LIST_ROWS {
        choice.first[page] = (picked + 1).saturating_sub(LIST_ROWS);
    }
    assert!(choice.first[page] <= picked, "at or above the record");
    assert!(picked < choice.first[page] + LIST_ROWS, "in view");
}

impl Editing {
    /// How many lines the page of `pool` lists.
    pub(super) fn listed(&self, pool: Pool) -> u32 {
        let Some(body) = self.triggers.as_deref() else { return 0 };
        let count = Lists::read(body).map_or(0, |l| l.listed(pool));
        assert!(count <= self.trigger_count(pool), "records of the pool");
        assert!(!body.is_empty(), "a chunk");
        count
    }

    /// The page chosen is shown: with no record selected, or one past the end, it selects its
    /// last (`ShowTab` 0056cb0e), and the trigger page names the Exists conditions from their
    /// objects ([`Lists::exists_names`]), which the original does to the world it saves, so it
    /// is no step of the history.
    pub(in crate::editor) fn show_page(&mut self, choice: &mut Choice) {
        let (pool, page) = (choice.pool(), choice.page);
        let count = self.listed(pool);
        if !choice.selected[page] || choice.picked[page] >= count {
            choice.picked[page] = count.saturating_sub(1);
        }
        reveal(choice, count);
        let shown = self.triggers.is_some() && pool == Pool::Trigger;
        let named = |l: &Lists<'_>| l.exists_names().unwrap_or_default();
        if let Some(body) = shown
            .then(|| self.rewritten_triggers(named, |l, n| !n.is_empty() && l.name_exists(n)))
            .flatten()
        {
            self.triggers = Some(body);
        }
        assert!(choice.picked[page] < count.max(1), "a record of the page");
        assert_eq!(self.listed(pool), count, "the same records");
    }
}
