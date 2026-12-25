//! The trigger screen's area page at the rectangles of its constructor
//! (`EESETSArea::EESETSArea` 0056d39a).
//!
//! **The original [sure, read from the constructor].** Besides the name every page has, the page
//! makes a combo box of three lines (strings 0x77ec "Select Rectangular Area", 0x77ed "Select
//! Continent Tile" and 0x77ee "Select Town Tile", the area's kind) at (329, 336) to (578, 354),
//! and at (329, 412) to (578, 431) either a label (0x7676, "No Area Selected") or a button
//! (0x7675, "Center Camera On Area"), the two sharing the rectangle and shown by whether an
//! area is chosen. The rectangle's corners are not fields: the map's click or drag sets them
//! (`HandleMouse_0056dccf`).
//!
//! The button's handler (the listener at vtable 0082df30, slot 1 `FUN_005601c5`) asks the page
//! for the point to show (`FUN_0056d9f3`: the anchor `+0x1c`, `+0x20` of a point area, the
//! rectangle's centre (`PTR_00823264`) of a dragged one) and looks at that tile
//! (`FUN_00401f3e`: the tile's middle, `+ _DAT_00824ad0`, at the height of its cell)
//! **[sure; likely that the rectangle's centre is the mean of its corners]**.
//!
//! **The port's [port].** The area is drawn on the map above the form, as the original's is
//! (`Editing::area_pick`, `editor::follow_area`). The camera
//! button looks at the middle of the area's place (`Editing::area_center`), keeping
//! the camera's height.

use super::{Choice, Field, Press, button, rect, shown, widget};
use crate::editor::combos::TechLists;
use crate::editor::panel::{Control, Widget, centred};
use crate::editor::triggers::Lists;
use view::layout::Rectangle;

/// The kind combo box's rectangle: left, top, width and height.
const KIND: (f32, f32, f32, f32) = (329.0, 336.0, 249.0, 18.0);
/// The label's and the button's: they share it.
const CENTER: (f32, f32, f32, f32) = (329.0, 412.0, 249.0, 19.0);

/// The page's controls for area `at`, with the kind combo box's rectangle when its list is open.
pub(super) fn controls(
    lists: &mut Lists<'_>,
    at: usize,
    (choice, techs): (&Choice, &TechLists),
    all: &mut Vec<Control>,
) -> Option<Rectangle> {
    super::object_page::name_box(lists, (super::Pool::Area, at), choice, all);
    let r = rect(KIND.0, KIND.1, KIND.2, KIND.3);
    let open = choice.open.is_some_and(|(field, _)| field == Field::AreaKind);
    let text = shown(lists, at, Field::AreaKind, techs);
    all.push(widget(r, &text, Press::Open(Field::AreaKind), (Widget::ComboBox, open)));
    let chosen = lists.areas.get(at).is_some_and(|area| place(area).is_some());
    if chosen {
        let at = rect(CENTER.0, CENTER.1, CENTER.2, CENTER.3);
        all.push(button(at, "Center Camera On Area", Press::CenterCamera, false));
    } else {
        all.push(centred((CENTER.0, CENTER.1, CENTER.2), "No Area Selected"));
    }
    assert!(CENTER.0 + CENTER.2 <= 578.0, "within the page's column");
    assert!(CENTER.1 >= KIND.1 + KIND.3, "the label under the combo box");
    open.then_some(r)
}

/// The place area has for its kind, as ordered corners (low x, low y, high x, high y): the
/// rectangle dragged when its flag `+0x68` is set, for a kind that picks a tile the anchor's
/// tile when `+0x69` is (`UpdateControlsFromData` 0056da64, then `SetAreaMode` 0056dbeb and
/// `FUN_0056d9f3`). None shows the No Area Selected label.
pub(in crate::editor) fn place(
    area: &scenario::triggers::Area<'_>,
) -> Option<(f32, f32, f32, f32)> {
    let (set, corners) = if area.kind == 0 {
        (area.flag_68, (area.x_min, area.y_min, area.x_max, area.y_max))
    } else {
        (area.anchor_set, (area.anchor_x, area.anchor_y, area.anchor_x, area.anchor_y))
    };
    let (x0, y0, x1, y1) = corners;
    let ordered = (x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1));
    assert!(area.kind != 0 || set == area.flag_68, "a rectangle's flag");
    let finite = [x0, y0, x1, y1].iter().all(|c| c.is_finite());
    assert!(!finite || (ordered.0 <= ordered.2 && ordered.1 <= ordered.3), "corners in order");
    (set != 0 && finite).then_some(ordered)
}

/// The tile the camera looks at for an area with corners `(low x, low y, high x, high y)`: the
/// middle of the rectangle's centre tile (`FUN_00401f3e` adds `_DAT_00824ad0` = 0.5).
pub(in crate::editor) fn center_of((x0, y0, x1, y1): (f32, f32, f32, f32)) -> (f32, f32) {
    assert!(x0 <= x1 && y0 <= y1, "ordered corners");
    let centre = (((x0 + x1) * 0.5).floor() + 0.5, ((y0 + y1) * 0.5).floor() + 0.5);
    assert!(centre.0 >= x0 && centre.1 >= y0, "inside the rectangle");
    centre
}

#[cfg(test)]
mod tests {
    use super::{CENTER, KIND, center_of};

    /// The rectangles are the constructor's (0056d39a): the combo box (329, 336) to (578, 354)
    /// and the label and button (329, 412) to (578, 431), from the floats 0x43a48000 = 329,
    /// 0x44108000 = 578, 0x43a80000 = 336, 0x43b18000 = 354, 0x43ce0000 = 412, 0x43d78000 = 431.
    #[test]
    fn the_area_page_keeps_the_constructors_rectangles() {
        assert_eq!(
            (KIND.0, KIND.1, KIND.0 + KIND.2, KIND.1 + KIND.3),
            (329.0, 336.0, 578.0, 354.0)
        );
        assert_eq!(
            (CENTER.0, CENTER.1, CENTER.0 + CENTER.2, CENTER.1 + CENTER.3),
            (329.0, 412.0, 578.0, 431.0)
        );
    }

    /// The camera looks at the middle of the area's centre tile (`FUN_00401f3e` adds 0.5).
    #[test]
    fn the_camera_button_looks_at_the_areas_centre_tile() {
        assert_eq!(center_of((10.0, 20.0, 19.0, 29.0)), (14.5, 24.5), "the mean 14.5 is tile 14");
        assert_eq!(center_of((4.0, 4.0, 4.0, 4.0)), (4.5, 4.5), "one tile");
    }
}
