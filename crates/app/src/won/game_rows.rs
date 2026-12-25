//! The game list's rows (`WONAPI::ServerDetailsItem`, 007aff50): the icon that opens a game and
//! the one that says who may join it, and under an open row the game's details as Empire Earth
//! paints them (`EELobbyServerDetailsItem::PaintDetailsHook` 0067b9cd): the options' names and
//! values in two pairs of columns, then the people in the game. The height kept for them is
//! nine lines (0067beb9).

use super::draw::{Canvas, Painter};
use super::tree::{Id, Rect};

/// What stands under an open row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Under {
    /// The details are asked for, or the asking failed.
    Text(String),
    Details(Box<Columns>),
}

/// The details' four columns (names, values, names, values), the people's label and names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Columns {
    pub columns: [Vec<String>; 4],
    pub players_label: String,
    pub players: Vec<String>,
}

/// One game's row beside its cells.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GameRow {
    /// Whether the game is in progress: its text is gray (007b0da0).
    pub in_progress: bool,
    /// The icons in the first column: opened or closed, and who may join.
    pub expander: Option<String>,
    pub status: Option<String>,
    /// The details, when the row is open.
    pub under: Option<Under>,
}

/// The lines the details take (0067beb9).
pub const DETAIL_LINES: i32 = 9;
/// Where the opening icon stands in the first column; the status is at its left (007b0b40).
const EXPANDER_X: i32 = 15;
/// The room after each of the four columns, and between the people's label and names.
const GAPS: [i32; 4] = [10, 50, 10, 50];
const PLAYERS_GAP: i32 = 10;

impl GameRow {
    /// The height under the row: the details' lines of `line` pixels when it is open.
    pub fn under_height(&self, line: i32) -> i32 {
        let height = if self.under.is_some() { DETAIL_LINES * line } else { 0 };
        assert!(height >= 0, "nothing is cut");
        assert_eq!(height == 0, self.under.is_none() || line == 0, "only an open row grows");
        height
    }
}

/// The row at `y` below the list's top, and how far below the row's own top it is. A row is
/// `height` tall and its details are lines of `line`.
pub fn row_at(rows: &[GameRow], height: i32, line: i32, y: i32) -> Option<(usize, i32)> {
    assert!(height > 0, "rows have height");
    let mut top = 0;
    for (index, row) in rows.iter().enumerate() {
        let below = top + height + row.under_height(line);
        if y >= top && y < below {
            return Some((index, y - top));
        }
        top = below;
    }
    assert!(y < 0 || y >= top, "past the last row");
    None
}

/// Where each of the four columns starts, and where the people's label and names do, given the
/// widest text of each column and the label's width: each column's width and its gap apart.
pub fn column_lefts(widths: [i32; 4], label: i32) -> ([i32; 4], i32, i32) {
    let mut x = 0;
    let lefts = std::array::from_fn(|column| {
        let left = x;
        x += widths[column] + GAPS[column];
        left
    });
    let names = x + PLAYERS_GAP + label;
    assert!(x >= GAPS.iter().sum(), "at least the gaps");
    assert!(names >= x, "the names after their label");
    (lefts, x, names)
}

impl Painter<'_, '_> {
    /// The icons of a game's row: its first column, each centred on the row's height.
    pub(super) fn game_icons(&self, canvas: &mut Canvas, row: &GameRow, line: Rect, clip: Rect) {
        for (icon, x) in [(&row.expander, EXPANDER_X), (&row.status, 0)] {
            let Some(path) = icon else { continue };
            let width = self.art.image(path).map_or(0, |i| i.width);
            let place = Rect { x: line.x + x, width, ..line };
            self.icon(canvas, path, place, clip);
        }
        assert!(line.height > 0, "a row has height");
    }

    /// What an open row shows in `place`, which starts at the second column under the row.
    pub(super) fn game_details(
        &self,
        canvas: &mut Canvas,
        list: Id,
        under: &Under,
        (place, clip): (Rect, Rect),
    ) {
        let font = self.build.font(list, &self.build.tree.node(list).props.font);
        let line = self.build.measure_height(&font);
        let width = |text: &str| self.build.measure_width(&font, text);
        let (text, link) = (self.scheme_colour("text"), self.scheme_colour("link"));
        let mut put = |at: (i32, i32), words: &str, colour: u32| {
            let (x, y) = (place.x + at.0, place.y + at.1);
            let place = Rect { x, y, width: width(words), height: line };
            let align = (super::tree::Align::Start, super::tree::Align::Center);
            self.text(canvas, &font, words, colour, (place, clip), align);
        };
        assert!(line > 0, "a line has height");
        let columns = match under {
            Under::Text(words) => {
                put((0, 0), words, text);
                return;
            }
            Under::Details(columns) => columns,
        };
        let widest = |column: &Vec<String>| column.iter().map(|t| width(t)).max().unwrap_or(0);
        let widths = [0, 1, 2, 3].map(|c: usize| widest(&columns.columns[c]));
        let (lefts, label, names) = column_lefts(widths, width(&columns.players_label));
        for (column, (words, x)) in columns.columns.iter().zip(lefts).enumerate() {
            let colour = if column % 2 == 0 { link } else { text };
            for (row, words) in (0..).zip(words) {
                put((x, row * line), words, colour);
            }
        }
        put((label, 0), &columns.players_label, link);
        for (row, name) in (0..).zip(&columns.players) {
            put((names, row * line), name, text);
        }
        assert!(columns.columns.iter().all(|c| c.len() < 9), "within the nine lines");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An open row is nine lines taller, so the rows under it move down, and a point finds its
    /// row and how far in it is; above and below the rows there is none.
    #[test]
    fn a_point_finds_its_row_under_an_open_one() {
        let open =
            GameRow { under: Some(Under::Text("Querying".to_owned())), ..GameRow::default() };
        let rows = [GameRow::default(), open, GameRow::default()];
        let at = |y| row_at(&rows, 20, 18, y);
        assert_eq!(at(-1), None);
        assert_eq!(at(0), Some((0, 0)));
        assert_eq!(at(19), Some((0, 19)));
        assert_eq!(at(20), Some((1, 0)));
        assert_eq!(at(20 + 20 + 9 * 18 - 1), Some((1, 19 + 9 * 18)));
        assert_eq!(at(20 + 20 + 9 * 18), Some((2, 0)));
        assert_eq!(at(60 + 9 * 18), None);
        assert_eq!(row_at(&[], 20, 18, 5), None);
    }

    /// 0067b9cd's gaps: 10 after a column of names and 50 after one of values.
    #[test]
    fn the_columns_stand_apart_as_the_original_paints_them() {
        let (lefts, label, names) = column_lefts([100, 80, 90, 40], 50);
        assert_eq!(lefts, [0, 110, 240, 340]);
        assert_eq!(label, 430);
        assert_eq!(names, 430 + 10 + 50);
    }
}
