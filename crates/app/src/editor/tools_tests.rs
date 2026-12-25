//! The editor's stroke line (`EEUIFSEPaint::MouseMove` 0059400b steps it a tile at a time)
//! and the panel's coordinates, with no scenario open: the tiles a stroke paints between two
//! mouse positions, and what a click on the panel's controls reaches.

use super::Editing;
use super::panel::{self, Action, Control, Tab};
use view::layout::Rectangle;

/// A stroke to the tile it is already on paints nothing; any other paints the tiles of the
/// points one apart from the start to the end, then the end, from the last back to the first
/// (`EEUIFSEPaint::MouseMove` 0059400b, the deque emptied from its back): a diagonal's points are
/// less than a tile apart on each axis, so some tiles come twice.
#[test]
fn a_stroke_steps_a_tiles_length_at_a_time() {
    assert!(Editing::line((5, 5), (5, 5)).is_empty());
    assert_eq!(Editing::line((5, 5), (6, 5)), [(6, 5), (5, 5)]);
    assert_eq!(Editing::line((5, 5), (5, 4)), [(5, 4), (5, 5)]);
    assert_eq!(Editing::line((2, 7), (5, 7)), [(5, 7), (4, 7), (3, 7), (2, 7)]);
    assert_eq!(Editing::line((6, 7), (3, 7)), [(3, 7), (4, 7), (5, 7), (6, 7)], "backwards too");
    let diagonal = [(3, 3), (2, 2), (2, 2), (1, 1), (0, 0), (0, 0)];
    assert_eq!(Editing::line((0, 0), (3, 3)), diagonal, "at 0.71 of a tile each axis");
}

/// Whatever the two tiles, every step moves one tile at most in each direction, the line runs
/// from the target back to the start, and a stroke across a whole map is cut at the step limit.
#[test]
fn a_stroke_never_jumps_and_is_bounded() {
    let mut state = 0x1234_5678_9abc_def1u64;
    let mut next = move |most: u64| {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        u32::try_from((state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) % most).unwrap()
    };
    for _ in 0..400 {
        let (from, to) = ((next(300), next(300)), (next(300), next(300)));
        let tiles = Editing::line(from, to);
        if from == to {
            assert!(tiles.is_empty(), "no move, no step");
            continue;
        }
        assert_eq!(tiles.first(), Some(&to), "the target first");
        assert_eq!(tiles.last(), Some(&from), "back to the start");
        for pair in tiles.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            assert!(a.0.abs_diff(b.0) <= 1 && a.1.abs_diff(b.1) <= 1, "{a:?} {b:?}");
        }
    }
    let far = Editing::line((0, 0), (100_000, 40_000));
    assert_eq!(far.len(), 1025, "cut at the stroke's step limit, and the end");
}

fn control(left: f32, top: f32, right: f32, bottom: f32, action: Option<Action>) -> Control {
    Control {
        rect: Rectangle { left, top, right, bottom },
        text: String::new(),
        action,
        on: false,
        swatch: None,
        slider: None,
        widget: panel::Widget::Button,
        side: panel::Side::Middle,
    }
}

/// A click reaches the topmost control with an action whose rectangle holds the point, the
/// left and top edges in and the right and bottom edges out; labels take no click.
#[test]
fn a_click_reaches_the_topmost_button_under_it() {
    let controls = [
        control(10.0, 10.0, 110.0, 40.0, Some(Action::Undo)),
        control(50.0, 10.0, 150.0, 40.0, Some(Action::Redo)),
        control(0.0, 0.0, 800.0, 600.0, None),
    ];
    assert_eq!(panel::hit(&controls, (20.0, 20.0)), Some(Action::Undo));
    assert_eq!(panel::hit(&controls, (60.0, 20.0)), Some(Action::Redo), "the later one is on top");
    assert_eq!(panel::hit(&controls, (10.0, 10.0)), Some(Action::Undo), "the corner is in");
    assert_eq!(panel::hit(&controls, (150.0, 20.0)), None, "the right edge is out");
    assert_eq!(panel::hit(&controls, (20.0, 40.0)), None, "the bottom edge is out");
    assert_eq!(panel::hit(&controls, (400.0, 300.0)), None, "a label takes no click");
    assert_eq!(panel::hit(&[], (1.0, 1.0)), None);
}

/// A frame point maps onto the 800 by 600 design in proportion; the design's own size is the
/// identity; the corner of any frame is the design's corner.
#[test]
fn frame_points_map_onto_the_design() {
    assert_eq!(panel::to_design((400, 300), (800, 600)), (400.0, 300.0));
    assert_eq!(panel::to_design((1024, 768), (1024, 768)), panel::DESIGN);
    assert_eq!(panel::to_design((960, 540), (1920, 1080)), (400.0, 300.0));
    assert_eq!(panel::to_design((0, 0), (1920, 1080)), (0.0, 0.0));
    assert_eq!(panel::to_design((-10, 5), (800, 600)), (-10.0, 5.0), "off the frame stays off");
}

/// Every tab's name is in the table once, the full-height tabs cover the map, and the
/// list has the terrain tab.
#[test]
fn the_tabs_are_listed_once() {
    for (at, (tab, _, caption)) in panel::TABS.iter().enumerate() {
        assert!(!caption.is_empty(), "{tab:?} has a caption");
        assert!(
            panel::TABS.iter().skip(at + 1).all(|(other, _, _)| other != tab),
            "{tab:?} listed twice"
        );
        assert!(!tab.full() || tab.covers(), "{tab:?}: a full tab covers the map");
    }
    assert!(panel::TABS.iter().any(|(tab, _, _)| *tab == Tab::Terrain));
}

/// The brush preview outlines the square the brush paints: side 2r + 1 tiles, centred on the
/// tile, for each of the five sizes.
#[test]
fn the_brush_preview_is_the_square_it_paints() {
    for radius in super::tools::BRUSH_RADII {
        let ((x0, y0), (x1, y1)) = super::tools::brush_outline((20, 30), radius);
        let side = i32::try_from(2 * radius + 1).unwrap();
        assert_eq!((x1 - x0, y1 - y0), (side, side), "radius {radius}");
        assert_eq!((x0 + x1 - 1) / 2, 20, "centred on x");
        assert_eq!((y0 + y1 - 1) / 2, 30, "centred on y");
    }
}
