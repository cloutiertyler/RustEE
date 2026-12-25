//! The combo boxes of the editor's panel pages: the Map tab's sizes, terrain and map type
//! (`EEUIFSEMap` 0059198c), the Players tab's count, epochs and civilizations (0056a60b) and the player combo box the Units tab shows (`EEUIFScenarioEditor`
//! 0058d3e1, control 0x149). Each shows its chosen line; pressing it opens the list of its lines
//! (`UIComboBox`), and one list is open at a time.

use super::panel::{Action, Control, DESIGN, Widget, button, rect};
use view::controls::ListBox;
use view::layout::Rectangle;

/// One of the panel's combo boxes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PanelBox {
    /// The new map's width (0x6b) and height (0x6c).
    Width,
    Height,
    /// Its default terrain (0x69).
    Terrain,
    /// The random map's type (0x6a) and size (0x72).
    MapType,
    MapSize,
    /// The blank map's height file (0x75, `height_file`).
    Elevation,
    /// The player the Units tab places for (0x149).
    Owner,
    /// The Players tab's Start and End Epoch and civilization of a row, 0 being the one for all
    /// (`player_pages::Lists`), its Max Players (0x15c), and the player its tech page shows
    /// (0x149 again, which that page moves to (5, 74), 00566307).
    StartEpoch(u8),
    EndEpoch(u8),
    Civilization(u8),
    MaxPlayers,
    TechPlayer,
}

/// The box whose list is open, and the first line its list shows.
pub(super) type Open = Option<(PanelBox, u32)>;

/// How many lines an open list shows at once, and a line's height, as the trigger forms'.
const ROWS: u32 = 8;
const LINE: f32 = 17.0;
/// The scroll buttons' width beside a list.
pub(super) const BAR: f32 = 18.0;

/// The drop button of `which` pressed, whose line chosen is `at`: its list opens with that line
/// in view, or closes when it was open.
pub(super) fn toggle(open: Open, which: PanelBox, at: usize) -> Open {
    if open.is_some_and(|(shown, _)| shown == which) {
        return None;
    }
    let first = u32::try_from(at).unwrap_or(0).saturating_sub(ROWS / 2);
    let opened = Some((which, first));
    assert!(opened != open, "another list");
    assert!(first as usize <= at, "the line chosen not above the first shown");
    opened
}

/// The open list scrolled by `lines`, held to the `count` lines it has.
pub(super) fn scroll(open: Open, lines: i32, count: usize) -> Open {
    let (which, first) = open?;
    let mut list = ListBox::new(u32::try_from(count).unwrap_or(0), ROWS);
    list.set_top(first);
    list.set_top(list.top().saturating_add_signed(lines));
    assert!(list.top() <= list.count(), "within the lines");
    Some((which, list.top()))
}

/// The box `which` at `r` showing line `at` of `lines`.
pub(super) fn combo(
    (which, r): (PanelBox, Rectangle),
    (lines, at): (&[String], usize),
    open: Open,
    all: &mut Vec<Control>,
) {
    let shown = lines.get(at).map_or("", String::as_str);
    let mut made =
        button(r, shown, Action::OpenBox(which), open.is_some_and(|(each, _)| each == which));
    made.widget = Widget::ComboBox;
    assert!(made.action == Some(Action::OpenBox(which)), "it opens its list");
    all.push(made);
}

/// The open list's lines under the box it belongs to (or over it, near the design's foot),
/// with scroll buttons when it has more than it shows. Pushed after a page's other controls, so
/// that a press finds its lines first.
pub(super) fn list(
    (lines, at): (&[String], usize),
    (which, first): (PanelBox, u32),
    all: &mut Vec<Control>,
) {
    let own = |c: &&Control| c.action == Some(Action::OpenBox(which));
    let Some(anchor) = all.iter().find(own).map(|c| c.rect) else { return };
    let count = u32::try_from(lines.len()).unwrap_or(0);
    let mut shown = ListBox::new(count, ROWS);
    shown.set_top(first);
    let rows = shown.page().min(count);
    #[allow(clippy::cast_precision_loss, reason = "a few rows")]
    let height = rows as f32 * LINE;
    let bar = if shown.scrolls() { BAR } else { 0.0 };
    let width = anchor.right - anchor.left;
    let top = if anchor.bottom + height <= DESIGN.1 { anchor.bottom } else { anchor.top - height };
    for row in 0..rows {
        let line = shown.top() + row;
        let Some(text) = lines.get(line as usize) else { break };
        #[allow(clippy::cast_precision_loss, reason = "a few rows")]
        let r = rect(anchor.left, top + row as f32 * LINE, width - bar, LINE);
        let mut made = button(r, text, Action::BoxLine(which, line), line as usize == at);
        made.widget = Widget::Line;
        all.push(made);
    }
    if shown.scrolls() {
        let left = anchor.right - bar;
        for (text, y, by) in [("^", top, -1), ("v", top + height * 0.5, 1)] {
            let r = rect(left, y, bar, height * 0.5);
            let mut made = button(r, text, Action::BoxScroll(by), false);
            made.widget = Widget::Line;
            all.push(made);
        }
    }
    assert!(rows <= ROWS, "a page at most");
    assert!(top >= 0.0, "on the design");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A press on a box opens its list with the chosen line in view, a second closes it, the
    /// scroll buttons stay within the lines, and the list's lines lie on the design, over the
    /// box when there is no room under it.
    #[test]
    fn a_box_opens_scrolls_and_closes() {
        let lines: Vec<String> = (0..25).map(|n| n.to_string()).collect();
        let open = toggle(None, PanelBox::Width, 20);
        assert_eq!(open, Some((PanelBox::Width, 16)));
        assert_eq!(toggle(open, PanelBox::Width, 20), None, "pressed again");
        assert_eq!(toggle(open, PanelBox::Height, 0), Some((PanelBox::Height, 0)), "another");
        assert_eq!(scroll(open, 5, 25), Some((PanelBox::Width, 17)), "held to the last page");
        assert_eq!(scroll(open, -100, 25), Some((PanelBox::Width, 0)));
        assert_eq!(scroll(None, 1, 25), None);
        let mut all = Vec::new();
        combo((PanelBox::Width, rect(130.0, 560.0, 74.0, 19.0)), (&lines, 20), open, &mut all);
        assert_eq!((all[0].text.as_str(), all[0].on), ("20", true));
        list((&lines, 20), open.unwrap(), &mut all);
        assert_eq!(all.len(), 1 + 8 + 2, "a page of lines and the scroll buttons");
        assert!(all[1..].iter().all(|c| c.rect.bottom <= 560.5), "over the box");
        assert!(all.iter().any(|c| c.on && c.action == Some(Action::BoxLine(PanelBox::Width, 20))));
        let before = all.len();
        list((&lines, 0), (PanelBox::Owner, 0), &mut all);
        assert_eq!(all.len(), before, "a box not shown has no list");
    }
}
