//! The scroll bars of the lobby's lists. The vertical one's: a combo box's open list, the file dialog's and
//! the other lists, and the chat. The original's is WON's `WONScrollContainer`
//! (`ScrollbarConditions: ..., Conditional`: shown when the content is taller than its place);
//! `original-lan-dropdown.png` shows it: 20 wide at the right edge, an arrow 20 high at each end,
//! and a thumb as long, of the track between them, as what shows is of the whole (50 of 160).
//! What a press on each part does is the usual Windows bar's **[likely: the code of the
//! container is not read]**; the wheel's three rows a notch are **[port]**. The horizontal one,
//! under a game list whose columns are wider than it, is the same bar turned on its side
//! ([`turned`]); its arrows move as far as they are wide **[port]**.

use super::build::Build;
use super::controls::{MARKUP, colour_runs};
use super::tree::{Id, Rect, Tree};

/// The bar's width and its arrows' height (`Scrollbar.png`'s pieces).
pub const SIDE: i32 = 20;
/// The shortest thumb (its picture's borders, 9 and 10, and a pixel between).
const THUMB_MIN: i32 = 20;
/// The rows a notch of the wheel scrolls.
pub const ROWS_A_NOTCH: i32 = 3;

/// A bar in its place, for `view` pixels shown of `content`, from `offset` down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
    pub rect: Rect,
    pub view: i32,
    pub content: i32,
    pub offset: i32,
}

/// What lies under a press on the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Up,
    Down,
    /// The track above the thumb, and below it.
    PageUp,
    PageDown,
    /// The thumb, held this far below its top.
    Thumb(i32),
}

impl Bar {
    /// The bar at the right edge of `place`; none when the content fits.
    pub fn of(place: Rect, (view, content): (i32, i32), offset: i32) -> Option<Bar> {
        if content <= view || place.width <= SIDE || place.height < 3 * SIDE {
            return None;
        }
        let rect = Rect { x: place.right() - SIDE, width: SIDE, ..place };
        let bar = Bar { rect, view: view.max(1), content, offset: 0 };
        let bar = Bar { offset: bar.held(offset), ..bar };
        assert!(bar.most() > 0, "something to scroll to");
        assert!(bar.rect.right() == place.right(), "at the right edge");
        Some(bar)
    }

    /// The furthest offset: the content's end at the view's.
    pub fn most(&self) -> i32 {
        assert!(self.view > 0, "something shows");
        assert!(self.content > self.view, "a bar only when not all shows");
        self.content - self.view
    }

    /// `offset` held to the content.
    pub fn held(&self, offset: i32) -> i32 {
        let held = offset.clamp(0, self.most());
        assert!(held + self.view <= self.content, "nothing past the content's end");
        held
    }

    /// The track, between the arrows.
    pub fn track(&self) -> Rect {
        let track =
            Rect { y: self.rect.y + SIDE, height: self.rect.height - 2 * SIDE, ..self.rect };
        assert!(track.height >= SIDE, "a track with room for the thumb");
        assert!(track.bottom() == self.rect.bottom() - SIDE, "the other arrow under it");
        track
    }

    /// The thumb in the track.
    pub fn thumb(&self) -> Rect {
        let track = self.track();
        let share = i64::from(track.height) * i64::from(self.view) / i64::from(self.content);
        let height = i32::try_from(share).unwrap_or(track.height).clamp(THUMB_MIN, track.height);
        let room = i64::from(track.height - height);
        let down = room * i64::from(self.offset) / i64::from(self.most().max(1));
        let y = track.y + i32::try_from(down).unwrap_or(0);
        assert!(y >= track.y && y + height <= track.bottom(), "inside the track");
        Rect { y, height, ..track }
    }

    /// The part at screen height `y`.
    pub fn part_at(&self, y: i32) -> Part {
        let (track, thumb) = (self.track(), self.thumb());
        assert!(thumb.y >= track.y, "below the first arrow");
        assert!(thumb.bottom() <= track.bottom(), "above the other");
        match y {
            _ if y < track.y => Part::Up,
            _ if y >= track.bottom() => Part::Down,
            _ if y < thumb.y => Part::PageUp,
            _ if y >= thumb.bottom() => Part::PageDown,
            _ => Part::Thumb(y - thumb.y),
        }
    }

    /// The offset a press on `part` goes to, in a list of rows `row` high.
    pub fn after(&self, part: Part, row: i32) -> i32 {
        assert!(row > 0, "rows with height");
        let page = (self.view - row).max(row);
        let offset = match part {
            Part::Up => self.offset - row,
            Part::Down => self.offset + row,
            Part::PageUp => self.offset - page,
            Part::PageDown => self.offset + page,
            Part::Thumb(_) => self.offset,
        };
        let held = self.held(offset);
        assert!((0..=self.most()).contains(&held), "on the content");
        held
    }

    /// The offset with the thumb held `grip` below its top and the pointer at `y`.
    pub fn dragged(&self, grip: i32, y: i32) -> i32 {
        let (track, thumb) = (self.track(), self.thumb());
        let room = i64::from((track.height - thumb.height).max(1));
        let down = i64::from(y - grip - track.y).clamp(0, room);
        let offset = i32::try_from(down * i64::from(self.most()) / room).unwrap_or(0);
        assert!((0..=self.most()).contains(&offset), "on the content");
        offset
    }
}

/// How much wider than its columns a list's content counts: the width its name column is
/// short by, with which the thumb is 3665 of NeoEE's 3663 **[measured]**.
const ACROSS_OVER: i32 = 4;

/// A rectangle with its x and y changed over: a horizontal bar is a vertical one so turned.
pub fn turned(rect: Rect) -> Rect {
    Rect { x: rect.y, y: rect.x, width: rect.height, height: rect.width }
}

/// The horizontal bar, [`turned`], of the list control `id` in `rect`, at the foot inside its
/// frame; none when its columns fit.
pub fn across_bar(tree: &Tree, id: Id, rect: Rect) -> Option<Bar> {
    let header = tree.node(tree.node(id).props.parts[0]?);
    let (view, extra) = (header.rect.width, header.props.column_extra);
    if extra <= 0 || !tree.node(id).kind.eq_ignore_ascii_case("wonlistctrl") {
        return None;
    }
    let inside =
        Rect { x: rect.x + 2, y: rect.y + 2, width: rect.width - 4, height: rect.height - 4 };
    let bar = Bar::of(turned(inside), (view, view + extra + ACROSS_OVER), header.props.across);
    assert!(bar.is_none_or(|b| turned(b.rect).bottom() == inside.bottom()), "at the foot");
    bar
}

/// Scrolls the list control `id`, shown in `rect`, to `offset` pixels right of its left edge.
pub fn across_to(tree: &mut Tree, id: Id, rect: Rect, offset: i32) {
    assert!((id as usize) < tree.nodes.len(), "a component");
    let Some(bar) = across_bar(tree, id, rect) else { return };
    let Some(header) = tree.node(id).props.parts[0] else { return };
    tree.node_mut(header).props.across = bar.held(offset);
    tree.relayout(header);
    tree.settle();
    assert!((0..=bar.most()).contains(&tree.node(header).props.across), "on the content");
}

/// The pixels a turn of the wheel moves a list of rows `row` high: positive down the content.
/// A notch is three rows, at least a pixel; a trackpad's swipe is its own points.
pub fn wheel_pixels(delta_y_thousandths: i32, precise: bool, row: i32) -> i32 {
    assert!(row > 0, "rows with height");
    let each = if precise { 1 } else { i64::from(ROWS_A_NOTCH * row) };
    let turned = -i64::from(delta_y_thousandths) * each / 1000;
    let moved = match turned {
        0 => -delta_y_thousandths.signum(),
        _ => i32::try_from(turned.clamp(-100_000, 100_000)).unwrap_or(0),
    };
    assert!(delta_y_thousandths != 0 || moved == 0, "a still wheel moves nothing");
    moved
}

/// A chat's line as painted: runs of text, each in its colour.
pub type ChatLine = Vec<(String, u32)>;

/// The kinds that scroll by their rows.
pub fn scrolls(build: &Build<'_>, id: Id) -> bool {
    let kind = &build.tree.node(id).kind;
    ["listarea", "multilistarea", "textarea"].iter().any(|k| kind.eq_ignore_ascii_case(k))
}

/// Whether a component is a chat's text, which shows its newest line at the foot.
pub fn is_chat(build: &Build<'_>, id: Id) -> bool {
    build.tree.node(id).kind.eq_ignore_ascii_case("textarea")
}

/// The height of a list's row: its font's line and two pixels, or its icons' height when they
/// are taller. NeoEE's user list at 3840 by 2160 has rows of 36, its icons' (dreXmod's 32 set,
/// 32 by 36), with the name centred on them, where the line is 20 **[measured:
/// `original-lan-room-host.png`, the name 12 pixels lower than a row of 20 puts it]**.
pub fn row_height(build: &Build<'_>, id: Id) -> i32 {
    let node = build.tree.node(id);
    let font = build.font(id, &node.props.font);
    let height = (build.measure_height(&font) + 2).max(node.props.row_icon_height);
    assert!(height > 0, "rows have height");
    assert!(node.props.row_icon_height >= 0, "an icon's height");
    height
}

/// How far in from its place a `MultiListArea` with its own columns (the room's players) draws
/// its rows, at the left and the top: its margins of 2 (`ListArea`'s constructor 006e5670,
/// `+0xc0` to `+0xcc`) inside its scroll container's frame of 2 **[the margins sure; the frame
/// likely: NeoEE's first row and icon stand 4 in, `original-lan-room-host.png`]**. The other
/// lists' cells keep the 3 measured for them.
pub fn rows_inset(build: &Build<'_>, id: Id) -> i32 {
    let node = build.tree.node(id);
    let inset = if node.props.dynamic_column.is_some() { 4 } else { 0 };
    assert!(inset == 0 || !is_chat(build, id), "a chat has no columns");
    assert!(inset < row_height(build, id), "less than a row");
    inset
}

/// The chat's lines wrapped to `width` pixels, 3 of them clear at each side, plain text in
/// `colour` and a marked line in its own colours.
pub fn chat_lines(build: &Build<'_>, id: Id, width: i32, colour: u32) -> Vec<ChatLine> {
    let node = build.tree.node(id);
    let font = build.font(id, &node.props.font);
    let room = (width - 6).max(1);
    let mut lines = Vec::new();
    for text in node.props.rows.iter().filter_map(|row| row.first()).take(256) {
        let runs = match text.strip_prefix(MARKUP) {
            Some(marked) => colour_runs(marked, colour),
            None => vec![(text.clone(), colour)],
        };
        let (mut line, mut across) = (ChatLine::new(), 0);
        for (run, colour) in &runs {
            for word in run.split_inclusive(' ') {
                let wide = build.measure_width(&font, word);
                if across > 0 && across + build.measure_width(&font, word.trim_end()) > room {
                    lines.push(std::mem::take(&mut line));
                    across = 0;
                }
                match line.last_mut().filter(|last| last.1 == *colour) {
                    Some(last) => last.0.push_str(word),
                    None => line.push((word.to_owned(), *colour)),
                }
                across += wide;
            }
        }
        lines.push(line);
    }
    assert!(lines.len() >= node.props.rows.len().min(256), "a line a row at least");
    lines
}

/// The bar of the list `id` shown in `rect`; none when all of it fits. A chat's offset is from
/// its newest line, so a new one shows while nobody has scrolled up.
pub fn list_bar(build: &Build<'_>, id: Id, rect: Rect) -> Option<Bar> {
    let node = build.tree.node(id);
    let (row, scroll) = (row_height(build, id), node.props.scroll);
    let chat = is_chat(build, id);
    let content = if chat {
        let whole = chat_lines(build, id, rect.width, 0).len();
        let count = if i32::try_from(whole).unwrap_or(0) * row > rect.height {
            chat_lines(build, id, rect.width - SIDE, 0).len()
        } else {
            whole
        };
        i32::try_from(count).unwrap_or(0) * row
    } else {
        let count = i32::try_from(node.props.rows.len().min(256)).unwrap_or(0);
        let under: i32 = node.props.game_rows.iter().map(|g| g.under_height(row - 2)).sum();
        count * row + under + rows_inset(build, id)
    };
    let bar = Bar::of(rect, (rect.height, content), 0)?;
    let offset = if chat { bar.most() - bar.held(scroll) } else { bar.held(scroll) };
    assert!(content > rect.height, "more than fits");
    Some(Bar { offset, ..bar })
}

/// Scrolls the list `id`, shown in `rect`, to `offset` pixels down its content.
pub fn scroll_to(build: &mut Build<'_>, id: Id, rect: Rect, offset: i32) {
    let Some(bar) = list_bar(build, id, rect) else { return };
    let held = bar.held(offset);
    let kept = if is_chat(build, id) { bar.most() - held } else { held };
    build.tree.node_mut(id).props.scroll = kept;
    assert!((0..=bar.most()).contains(&kept), "on the content");
    assert!(list_bar(build, id, rect).is_some_and(|b| b.offset == held), "where asked");
}

/// A click on the list `id`, shown in `rect`, at `point`: whether it was on its scroll bar,
/// which then moved.
pub fn bar_clicked(build: &mut Build<'_>, id: Id, rect: Rect, point: (i32, i32)) -> bool {
    let Some(bar) = list_bar(build, id, rect).filter(|b| b.rect.contains(point)) else {
        return false;
    };
    let row = row_height(build, id);
    assert!(scrolls(build, id), "a list");
    assert!(rect.contains(point), "its bar is inside it");
    scroll_to(build, id, rect, bar.after(bar.part_at(point.1), row));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLACE: Rect = Rect { x: 10, y: 100, width: 200, height: 200 };

    /// The original's picture of the Map Type list: 198 of 637 pixels shown, so a thumb 49
    /// long at the top of a track of 160. Content that fits has no bar.
    #[test]
    fn the_thumb_is_the_share_shown() {
        let bar = Bar::of(PLACE, (198, 637), 0).unwrap();
        assert_eq!(bar.rect, Rect { x: 190, y: 100, width: 20, height: 200 });
        assert_eq!(bar.track(), Rect { x: 190, y: 120, width: 20, height: 160 });
        assert_eq!(bar.thumb(), Rect { x: 190, y: 120, width: 20, height: 49 });
        let end = Bar::of(PLACE, (198, 637), 10_000).unwrap();
        assert_eq!(end.offset, 439, "held to the end");
        assert_eq!(end.thumb().bottom(), end.track().bottom());
        assert!(Bar::of(PLACE, (198, 198), 0).is_none());
    }

    /// The arrows move a row, the track a page less a row, and the thumb follows the pointer
    /// to both ends.
    #[test]
    fn presses_and_drags_scroll() {
        let bar = Bar::of(PLACE, (198, 637), 100).unwrap();
        assert_eq!(bar.part_at(105), Part::Up);
        assert_eq!(bar.part_at(290), Part::Down);
        assert_eq!(bar.after(Part::Up, 16), 84);
        assert_eq!(bar.after(Part::Down, 16), 116);
        assert_eq!(bar.part_at(270), Part::PageDown);
        assert_eq!(bar.after(Part::PageDown, 16), 100 + 182);
        assert_eq!(bar.after(Part::PageUp, 16), 0);
        let thumb = bar.thumb();
        assert_eq!(bar.part_at(thumb.y + 7), Part::Thumb(7));
        assert_eq!(bar.dragged(7, 0), 0);
        assert_eq!(bar.dragged(7, 1000), bar.most());
    }

    /// A notch toward the person goes three rows down; a swipe its points; a small turn still
    /// moves.
    #[test]
    fn the_wheel_turns_into_pixels() {
        assert_eq!(wheel_pixels(-1000, false, 16), 48);
        assert_eq!(wheel_pixels(1000, false, 16), -48);
        assert_eq!(wheel_pixels(-5000, true, 16), 5);
        assert_eq!(wheel_pixels(-10, true, 16), 1);
        assert_eq!(wheel_pixels(0, false, 16), 0);
    }
}
