//! The Units tab (`EESEUnit::EESEUnit_0058a70e`) at its constructor's rectangles: a column over
//! the map's left, from the screen's top to the panel (`OnShow` 0058bf37 moves the map's
//! viewport to x 225 and draws the column, `textures\scenunit`, 225 wide and 438 high), with
//! the six kinds of unit as icons, the World Player and Players radios, the player's combo box,
//! the three sorts and the unit list; and on the panel the chosen units' cargo, its Remove and
//! the rotation button, whose arrow turns with the facing (`EEUIFSEBRotation` 00589fdd).
//!
//! On the panel's left is the status box of the unit chosen (`status_box`). What the port adds:
//! the chosen units in words, the Move, Copy and Delete buttons, and Undo and Redo **[port]**.

use super::boxes::{self, Open, PanelBox};
use super::panel::{Action, Control, Widget, button, label, rect};
use view::layout::Rectangle;

/// The column's width and height (the viewport's new left edge, and the panel's top).
pub(super) const COLUMN: (f32, f32) = (225.0, 438.0);

/// The six kinds' buttons, 35 by 25 side by side from the corner (table `DAT_008add50`): where
/// each icon lies in `textures\SE Buttons`, its normal one and the one shown while it is the
/// kind chosen; their tips are strings 0x2135, 0x2139, 0x2136, 0x2138, 0x2137 and 0x2134 (Land
/// Units, Air Units, Naval Units, Structures, Heroes, Resources).
pub(super) const KIND_ICONS: [[(f32, f32); 2]; 6] = [
    [(0.0, 146.0), (37.0, 146.0)],
    [(74.0, 146.0), (111.0, 146.0)],
    [(148.0, 146.0), (185.0, 146.0)],
    [(0.0, 171.0), (37.0, 171.0)],
    [(74.0, 171.0), (111.0, 171.0)],
    [(148.0, 171.0), (185.0, 171.0)],
];
pub(super) const KIND_SIZE: (f32, f32) = (35.0, 25.0);
const _: () = assert!(KIND_ICONS.len() == super::placing::FILTERS as usize, "a kind a filter");

/// The rows of the unit list (0x3f1, 212 by 313 from (0, 125)) and their height.
pub(super) const ROWS: usize = 24;
const LIST_HEIGHT: f32 = 24.0 * ROW_HEIGHT;
const ROW_HEIGHT: f32 = 13.0;
const LIST: (f32, f32, f32) = (0.0, 125.0, 212.0);
const _: () = assert!(ROWS == 24 && LIST_HEIGHT <= 313.0, "inside the list box");
/// The rows the cargo list shows at once: its 99 pixels of 14-pixel lines **[port: the
/// original's list scrolls; the port shows the first rows]**.
const CARGO_ROWS: usize = 6;
/// A radio's height and the space from one to the next (its font's height, and 2).
const RADIO_HEIGHT: f32 = 14.0;
const RADIO_GAP: f32 = 2.0;

/// What the page shows.
#[derive(Clone, Copy, Debug)]
pub(super) struct Page<'a> {
    /// Each caption of [`CAPTIONS`].
    pub captions: &'a [String],
    /// The kind of unit, the owner (0 the world) and the sort chosen.
    pub filter: u8,
    pub owner: u8,
    pub sort: u8,
    /// The players' names, and the line of the one placed for.
    pub players: &'a [String],
    pub player: usize,
    pub open: Open,
    /// The unit list's lines in view with their places, and the one chosen.
    pub rows: &'a [(usize, String)],
    pub at: usize,
    /// The chosen units in words, and what the next click does.
    pub unit: Option<&'a str>,
    pub armed: &'a str,
    pub facing: u32,
    /// The cargo list when it shows (`EESEUnit::ShowCargo`): its lines and the one chosen.
    pub cargo: Option<(&'a [String], Option<usize>)>,
}

/// The tab's strings and the words without the user's DLL: World Player, Players, Sort, the three
/// sorts (Alpha, Epoch, Family), Cargo and Remove.
const CAPTIONS: [(u32, &str); 8] = [
    (0x5049, "World Player"),
    (0x5026, "Players"),
    (0x503d, "Sort"),
    (0x5038, "Alpha"),
    (0x5039, "Epoch"),
    (0x503a, "Family"),
    (0x503c, "Cargo"),
    (0x503b, "Remove"),
];

/// The tab's captions from the user's strings.
pub(super) fn captions(string: &dyn Fn(u32) -> Option<String>) -> Vec<String> {
    let word = |(id, plain): &(u32, &str)| {
        string(*id).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| (*plain).to_owned())
    };
    let words: Vec<String> = CAPTIONS.iter().map(word).collect();
    assert_eq!(words.len(), CAPTIONS.len(), "a word each");
    assert!(words.iter().all(|w| !w.is_empty()), "something to show");
    words
}

/// The owner the page places for with the Players radio on: the owner chosen, or the first player
/// when it was the world.
pub(super) fn players_owner(owner: u8, line: usize) -> u8 {
    let player = u8::try_from(line + 1).unwrap_or(16).min(16);
    let owner = if owner == 0 { player } else { owner };
    assert!((1..=16).contains(&owner), "a player's slot");
    owner
}

/// The tab's controls.
pub(super) fn controls(page: &Page<'_>, all: &mut Vec<Control>) {
    let word = |at: usize| page.captions.get(at).map_or("", String::as_str);
    let radio = |(x, y, width): (f32, f32, f32), text: &str, action: Action, on: bool| {
        let mut made = button(rect(x, y, width, RADIO_HEIGHT), text, action, on);
        made.widget = Widget::RadioButton;
        made
    };
    for kind in 0..super::placing::FILTERS {
        let r = rect(f32::from(kind) * KIND_SIZE.0, 0.0, KIND_SIZE.0, KIND_SIZE.1);
        all.push(button(r, "", Action::UnitFilter(kind), kind == page.filter));
    }
    let world = page.owner == 0;
    let below = RADIO_HEIGHT - 1.0 + RADIO_GAP;
    all.push(radio((0.0, 30.0, 139.0), word(0), Action::UnitWorld(true), world));
    all.push(radio((0.0, 30.0 + below, 139.0), word(1), Action::UnitWorld(false), !world));
    if !world {
        let r = rect(0.0, 30.0 + 2.0 * below, 139.0, 19.0);
        boxes::combo((PanelBox::Owner, r), (page.players, page.player), page.open, all);
    }
    all.push(label(145.0, 28.0, word(2)));
    for sort in 0..super::placing::SORTS {
        let y = 30.0 + below * f32::from(sort + 1);
        let text = word(3 + usize::from(sort));
        all.push(radio((145.0, y, 66.0), text, Action::UnitSort(sort), sort == page.sort));
    }
    for (at, (place, line)) in page.rows.iter().enumerate().take(ROWS) {
        #[allow(clippy::cast_precision_loss, reason = "a few rows")]
        let y = LIST.1 + at as f32 * ROW_HEIGHT;
        let r = rect(LIST.0, y, LIST.2, ROW_HEIGHT);
        let mut made = button(r, line, Action::UnitPick(*place), *place == page.at);
        made.widget = Widget::Line;
        all.push(made);
    }
    panel(page, all);
    if let Some(open) = page.open.filter(|(which, _)| *which == PanelBox::Owner) {
        boxes::list((page.players, page.player), open, all);
    }
    assert!(page.facing < 8, "one of eight facings");
    assert!(all.iter().filter(|c| c.on).count() >= 4, "a tab, a kind, an owner and a sort");
}

/// The page's part on the panel: the cargo (label at (260, 445), list 225 by 99 from (260, 465),
/// Remove 100 by 25 at its right at y 539), the rotation button, 50 square at (500, 465), and the
/// port's own buttons.
fn panel(page: &Page<'_>, all: &mut Vec<Control>) {
    // The status box takes the panel's left (`status_box`), so the port's words stand under the
    // cargo's place and its buttons between the rotation's and the map preview.
    if page.cargo.is_none() {
        let chosen = page.unit.unwrap_or("Click a unit to choose it.");
        all.push(label(260.0, 522.0, chosen));
    }
    all.push(label(260.0, 548.0, page.armed));
    let buttons = [
        ("Move", Action::Move),
        ("Copy", Action::Copy),
        ("Delete", Action::Delete),
        ("Place", Action::Place),
        ("UNDO", Action::Undo),
        ("REDO", Action::Redo),
    ];
    for (at, (text, action)) in buttons.into_iter().enumerate() {
        #[allow(clippy::cast_precision_loss, reason = "six buttons")]
        let r = rect(566.0, 445.0 + at as f32 * 15.5, 90.0, 15.0);
        all.push(button(r, text, action, false));
    }
    all.push(button(rect(500.0, 465.0, 50.0, 50.0), "", Action::Rotate(1), false));
    let Some((lines, at)) = page.cargo else { return };
    let word = |at: usize| page.captions.get(at).map_or("", String::as_str);
    all.push(label(260.0, 445.0, word(6)));
    for (row, line) in lines.iter().enumerate().take(CARGO_ROWS) {
        #[allow(clippy::cast_precision_loss, reason = "a few rows")]
        let r = rect(260.0, 465.0 + row as f32 * 14.0, 225.0, 13.0);
        let mut made = button(r, line, Action::CargoLine(row), at == Some(row));
        made.widget = Widget::Line;
        all.push(made);
    }
    all.push(button(rect(486.0, 539.0, 100.0, 25.0), word(7), Action::RemoveCargo, false));
    assert!(at.is_none_or(|c| c < lines.len()), "a line of the list");
    assert!(all.iter().all(|c| c.rect.bottom <= super::panel::DESIGN.1), "on the design");
}

/// The rotation button's picture for facing index `facing`: its place in `textures\SE Buttons`, 50
/// texels square, and the quarter turns it is drawn with. The bitmaps are two pairs, normal and
/// pressed, side by side from the corner: the first for an even index, the second for an odd one
/// (`UpdateBitmaps` 0058a406), and each is turned by half the index, rounded down, times a right
/// angle (`ButtonUp` 0058a2e5) **[likely: to the left, as the facings go]**.
pub(super) fn rotation_icon(facing: u32) -> (Rectangle, u32) {
    let left = if facing & 1 == 0 { 0.0 } else { 100.0 };
    let turns = facing >> 1;
    assert!(facing < 8, "one of eight facings");
    assert!(turns < 4, "less than a whole turn");
    (rect(left, 0.0, 50.0, 50.0), turns)
}

/// `texels` (a square of `side`) turned left by `turns` quarters.
pub(super) fn turned(texels: &[u32], side: usize, turns: u32) -> Vec<u32> {
    assert_eq!(texels.len(), side * side, "a square");
    let mut now = texels.to_vec();
    for _ in 0..turns % 4 {
        let from = now.clone();
        for y in 0..side {
            for x in 0..side {
                now[(side - 1 - x) * side + y] = from[y * side + x];
            }
        }
    }
    assert_eq!(now.len(), texels.len(), "the same size");
    now
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page<'a>(captions: &'a [String], players: &'a [String]) -> Page<'a> {
        Page {
            captions,
            filter: 0,
            owner: 1,
            sort: 0,
            players,
            player: 0,
            open: None,
            rows: &[],
            at: 0,
            unit: None,
            armed: "",
            facing: 1,
            cargo: None,
        }
    }

    /// The column's controls stand at the constructor's rectangles: the kinds' icons 35 apart
    /// along the top, the player's box only for the Players radio, the cargo only when units
    /// with room are chosen.
    #[test]
    fn the_column_is_the_originals() {
        let captions = captions(&|_| None);
        let players = ["One".to_owned(), "Two".to_owned()];
        let mut all = vec![button(rect(0.0, 567.0, 31.0, 31.0), "", Action::Undo, true)];
        controls(&page(&captions, &players), &mut all);
        let at = |all: &[Control], action: Action| {
            all.iter().find(|c| c.action == Some(action)).map(|c| (c.rect.left, c.rect.top))
        };
        assert_eq!(at(&all, Action::UnitFilter(5)), Some((175.0, 0.0)));
        assert_eq!(at(&all, Action::UnitWorld(true)), Some((0.0, 30.0)));
        assert_eq!(at(&all, Action::Rotate(1)), Some((500.0, 465.0)));
        assert_eq!(at(&all, Action::OpenBox(PanelBox::Owner)), Some((0.0, 60.0)));
        assert_eq!(at(&all, Action::RemoveCargo), None, "no cargo to show");
        let world =
            Page { owner: 0, cargo: Some((&players, Some(1))), ..page(&captions, &players) };
        let mut all = vec![button(rect(0.0, 567.0, 31.0, 31.0), "", Action::Undo, true)];
        controls(&world, &mut all);
        assert_eq!(at(&all, Action::OpenBox(PanelBox::Owner)), None, "the world has no player");
        assert_eq!(at(&all, Action::RemoveCargo), Some((486.0, 539.0)));
        assert_eq!((players_owner(0, 2), players_owner(5, 2)), (3, 5));
    }

    /// The arrow's pair follows the index's low bit and its turn the rest; four quarter turns
    /// bring a picture back, and one puts its right column on top.
    #[test]
    fn the_arrow_turns_with_the_facing() {
        assert_eq!(rotation_icon(0), (rect(0.0, 0.0, 50.0, 50.0), 0));
        assert_eq!(rotation_icon(7), (rect(100.0, 0.0, 50.0, 50.0), 3));
        let texels = [1, 2, 3, 4];
        assert_eq!(turned(&texels, 2, 1), [2, 4, 1, 3]);
        assert_eq!(turned(&texels, 2, 4), texels);
    }
}
