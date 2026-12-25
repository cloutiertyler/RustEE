//! The lobby's control painting, on a blank canvas and without the install's files: the clip
//! and the canvas bound every pixel a drawing helper writes, empty rectangles draw nothing,
//! colour values resolve through the scheme as the lobby's do (`0x80000000 | n` is standard
//! colour `n`), and the colour chooser (`EELobbyColorChooser::Paint` 006772c3) paints one
//! swatch for each colour no other player holds, in that colour, framed when hovered.

use super::super::build::{Build, Files, FontSpec, Measure};
use super::super::draw::{Art, Canvas, Painter};
use super::super::input::{Chooser, Input};
use super::super::tree::{Colour, Rect};
use super::*;

struct Fixed;

impl Measure for Fixed {
    fn width(&self, _: &FontSpec, text: &str) -> i32 {
        8 * i32::try_from(text.chars().count()).unwrap_or(0)
    }
    fn height(&self, font: &FontSpec) -> i32 {
        font.pixels() + 3
    }
    fn image_size(&self, _: &str) -> Option<(i32, i32)> {
        None
    }
}

struct Nothing;

impl Files for Nothing {
    fn read(&self, _: &str) -> Option<Vec<u8>> {
        None
    }
}

const SCREEN: Rect = Rect { x: 0, y: 0, width: 200, height: 160 };

fn pixel(canvas: &Canvas, x: i32, y: i32) -> u32 {
    canvas.pixels[usize::try_from(y * canvas.width + x).unwrap()]
}

fn painted(canvas: &Canvas) -> usize {
    canvas.pixels.iter().filter(|p| **p != 0).count()
}

/// A fill is cut by the clip and by the canvas: nothing lands outside either, and a fill
/// wholly outside draws nothing.
#[test]
fn fills_and_outlines_stay_inside_the_clip_and_the_canvas() {
    let mut canvas = Canvas::new(20, 10);
    let clip = Rect { x: 2, y: 2, width: 10, height: 5 };
    canvas_fill(&mut canvas, Rect { x: -5, y: -5, width: 100, height: 100 }, clip, 0xff_0000);
    assert_eq!(painted(&canvas), 50, "the clip's area");
    assert_eq!(pixel(&canvas, 2, 2), 0xff_0000);
    assert_eq!(pixel(&canvas, 1, 2), 0, "left of the clip");
    assert_eq!(pixel(&canvas, 12, 2), 0, "right of the clip");
    let mut canvas = Canvas::new(20, 10);
    let all = Rect { x: 0, y: 0, width: 20, height: 10 };
    canvas_fill(&mut canvas, Rect { x: 15, y: 5, width: 100, height: 100 }, all, 1);
    assert_eq!(painted(&canvas), 5 * 5, "cut by the canvas's far corner");
    canvas_fill(&mut canvas, Rect { x: 50, y: 50, width: 4, height: 4 }, all, 1);
    assert_eq!(painted(&canvas), 25, "wholly outside");
}

/// An outline is the rectangle's border only; one with no width or no height draws nothing.
#[test]
fn an_outline_is_the_border_and_an_empty_rectangle_has_none() {
    let mut canvas = Canvas::new(20, 10);
    let all = Rect { x: 0, y: 0, width: 20, height: 10 };
    outline_rect(&mut canvas, Rect { x: 2, y: 2, width: 6, height: 4 }, all, 0x00_ff00);
    assert_eq!(painted(&canvas), 6 * 2 + 2 * 2, "two rows and two inner columns of two");
    assert_eq!(pixel(&canvas, 4, 3), 0, "the inside is left");
    for empty in [
        Rect { x: 2, y: 2, width: 0, height: 4 },
        Rect { x: 2, y: 2, width: 4, height: 0 },
        Rect { x: 2, y: 2, width: -3, height: 4 },
    ] {
        let mut canvas = Canvas::new(20, 10);
        outline_rect(&mut canvas, empty, all, 1);
        edges(&mut canvas, empty, all, 1, 2);
        assert_eq!(painted(&canvas), 0, "{empty:?}");
    }
    let mut canvas = Canvas::new(20, 10);
    edges(&mut canvas, Rect { x: 1, y: 1, width: 5, height: 5 }, all, 7, 9);
    assert_eq!(pixel(&canvas, 1, 3), 7, "the left edge is the first colour");
    assert_eq!(pixel(&canvas, 3, 1), 7, "the top edge is the first colour");
    assert_eq!(pixel(&canvas, 5, 3), 9, "the right edge is the second");
    assert_eq!(pixel(&canvas, 3, 5), 9, "the bottom edge is the second");
}

/// Plain values are themselves; a standard colour comes from the scheme, or the scheme's
/// built-in default when the script gives none; a number past the table reads as `text`.
#[test]
fn colour_values_resolve_through_the_scheme() {
    let files = Nothing;
    let mut build = Build::new(&files, &Fixed);
    let art = Art::new(&files);
    let colours = [0; 16];
    let defaults = |build: &Build<'_>| {
        let painter = Painter { build, art: &art, states: Default::default(), colours };
        let results: Vec<u32> = (0..17).map(|n| painter.resolve(0x8000_0000 | n)).collect();
        (painter.resolve(0x12_3456), painter.resolve(0x8000_0063), results)
    };
    let (plain, past, standard) = defaults(&build);
    assert_eq!(plain, 0x12_3456);
    assert_eq!(past, 0xff_ffff, "past the table: text, white by default");
    assert_eq!(standard[5], 0xff_ffff, "ButtonText");
    assert_eq!(standard[6], 0xac_a899, "GrayText");
    assert_eq!(standard[0], 0x71_6f64, "3DDarkShadow");
    assert_eq!(standard[7], 0x31_6ac5, "HiLight");
    assert_eq!(standard[11], 0, "MenuBack has no default");
    assert_eq!(STANDARD_COLOURS.len(), 17);
    build.scheme.insert("menuback".to_owned(), 0x33_4455);
    build.scheme.insert("text".to_owned(), 0x01_0203);
    let (_, past, standard) = defaults(&build);
    assert_eq!(standard[11], 0x33_4455, "the scheme's own");
    assert_eq!(past, 0x01_0203, "text from the scheme");
    let painter = Painter { build: &build, art: &art, states: Default::default(), colours };
    assert_eq!(painter.colour_of(&Colour::Value(0xabcdef)), 0xab_cdef);
    assert_eq!(painter.colour_of(&Colour::Scheme("no such".to_owned())), 0);
}

/// Words fill a line while it fits the width; one word wider than the width has a line of
/// its own; no text has no lines.
#[test]
fn wrapping_fills_lines_to_the_width() {
    let files = Nothing;
    let build = Build::new(&files, &Fixed);
    let art = Art::new(&files);
    let painter =
        Painter { build: &build, art: &art, states: Default::default(), colours: [0; 16] };
    let font = build.font(build.root, "");
    let lines = |text: &str, width: i32| painter.wrap(&font, text, width);
    assert_eq!(lines("aa bb cc", 40), ["aa bb", "cc"], "eight pixels a letter: 40 holds five");
    assert_eq!(lines("aa bb cc", 64), ["aa bb cc"]);
    assert_eq!(lines("alphabet b", 16), ["alphabet", "b"], "a long word stands alone");
    assert!(lines("", 40).is_empty());
    assert_eq!(lines("one", 0), ["one"], "no width still keeps the word");
}

/// The chooser paints each free colour as a swatch in its colour with the chooser's outline,
/// leaves the places of taken colours bare, and frames the hovered one; nothing open means
/// nothing drawn.
#[test]
fn the_chooser_paints_the_free_colours() {
    let files = Nothing;
    let build = Build::new(&files, &Fixed);
    let art = Art::new(&files);
    let colours: [u32; 16] = std::array::from_fn(|n| 0x10_0000 + u32::try_from(n).unwrap());
    let painter = Painter { build: &build, art: &art, states: Default::default(), colours };
    let mut blank = Canvas::new(SCREEN.width, SCREEN.height);
    painter.overlay(&mut blank, &Input::default(), SCREEN);
    assert_eq!(painted(&blank), 0, "nothing open");
    let mut taken = [false; 16];
    taken[3] = true;
    taken[10] = true;
    let rect = Rect { x: 10, y: 10, width: CHOOSER_SIDE, height: CHOOSER_SIDE };
    let chooser = Chooser { button: 0, rect, hovered: 5, taken };
    let input = Input { chooser: Some(chooser), ..Input::default() };
    let mut canvas = Canvas::new(SCREEN.width, SCREEN.height);
    painter.overlay(&mut canvas, &input, SCREEN);
    let centre = |index: i32| {
        let x = rect.x + SWATCH_MARGIN + (index % 4) * SWATCH_STEP + SWATCH / 2;
        let y = rect.y + SWATCH_MARGIN + (index / 4) * SWATCH_STEP + SWATCH / 2;
        (x, y)
    };
    for index in 0..16i32 {
        let (x, y) = centre(index);
        let expected = if taken[index as usize] {
            painter.resolve(0x8000_000b)
        } else {
            colours[index as usize]
        };
        assert_eq!(pixel(&canvas, x, y), expected, "swatch {index}");
    }
    let (x, y) = centre(0);
    assert_eq!(pixel(&canvas, x - SWATCH / 2, y), SWATCH_OUTLINE, "an unhovered outline");
    assert_eq!(pixel(&canvas, 0, 0), 0, "nothing outside the chooser");
}

/// A chat longer than its place shows its newest lines, its words wrapped to the width its bar
/// leaves; scrolled up it keeps to the content, and a list scrolls from its first row. A click
/// on the bar's arrow moves a row, and one beside the bar is the list's.
#[test]
fn a_full_chat_shows_its_newest_line() {
    use super::super::scroll;
    let files = Nothing;
    let mut build = Build::new(&files, &Fixed);
    let chat = build.tree.add("TextArea", "ChatOutput", None).unwrap();
    let place = Rect { x: 0, y: 0, width: 150, height: 100 };
    build.tree.node_mut(chat).props.rows = vec![vec!["hello".to_owned()]];
    assert_eq!(scroll::list_bar(&build, chat, place), None, "one line fits");
    let long = "a line of words wider than the chat".to_owned();
    build.tree.node_mut(chat).props.rows = (0..30).map(|_| vec![long.clone()]).collect();
    // 15 characters of 8 pixels fit in 130 less 6: "a line of " and "words", "wider than ", ...
    let lines = scroll::chat_lines(&build, chat, 130, 0);
    assert_eq!(lines.len(), 30 * 3);
    assert_eq!(lines[0], [("a line of words ".to_owned(), 0)]);
    let row = scroll::row_height(&build, chat);
    let bar = scroll::list_bar(&build, chat, place).expect("more than fits");
    assert_eq!(bar.content, 90 * row);
    assert_eq!(bar.offset, bar.most(), "the newest line at the foot");
    scroll::scroll_to(&mut build, chat, place, -50);
    assert_eq!(scroll::list_bar(&build, chat, place).unwrap().offset, 0, "held to the first");
    assert!(scroll::bar_clicked(&mut build, chat, place, (140, 95)), "the down arrow");
    assert_eq!(scroll::list_bar(&build, chat, place).unwrap().offset, row);
    assert!(!scroll::bar_clicked(&mut build, chat, place, (20, 95)), "beside the bar");
    let list = build.tree.add("ListArea", "FileList", None).unwrap();
    build.tree.node_mut(list).props.rows = (0..30).map(|n| vec![n.to_string()]).collect();
    assert_eq!(scroll::list_bar(&build, list, place).unwrap().offset, 0, "from its first row");
    scroll::scroll_to(&mut build, list, place, 10_000);
    let end = scroll::list_bar(&build, list, place).unwrap();
    assert_eq!(end.offset, 30 * row - 100, "to its last");
}

/// A list's rows are its font's line and two, or its icons' height when they are taller, as
/// NeoEE's user list's are the 36 of dreXmod's 32 set at 3840 by 2160; the bar counts them so.
#[test]
fn a_row_is_as_tall_as_its_icons() {
    use super::super::scroll;
    let files = Nothing;
    let mut build = Build::new(&files, &Fixed);
    let list = build.tree.add("MultiListArea", "UserList", None).unwrap();
    build.tree.node_mut(list).props.rows = (0..10).map(|n| vec![n.to_string()]).collect();
    let line = scroll::row_height(&build, list);
    assert!(line < 36, "a line shorter than the icons");
    build.tree.node_mut(list).props.row_icon_height = 36;
    assert_eq!(scroll::row_height(&build, list), 36);
    let place = Rect { x: 0, y: 0, width: 150, height: 100 };
    assert_eq!(scroll::list_bar(&build, list, place).unwrap().content, 360, "ten rows of 36");
    build.tree.node_mut(list).props.row_icon_height = line - 1;
    assert_eq!(scroll::row_height(&build, list), line, "a short icon leaves the line");
}
