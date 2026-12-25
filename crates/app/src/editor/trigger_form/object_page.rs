//! The trigger screen's object page at the rectangles of its constructor
//! (`EESETSObject::EESETSObject` 0057ed81), one screen, as the original draws it.
//!
//! **The original [sure, read from the constructor; floats from `Empire Earth.exe`].** The page
//! is a form of fixed rectangles on the 800 by 600 design. Two radio buttons (`UIRadioButton`,
//! ids 0x834 and 0x835, strings 0x7664 "Select On Map" and 0x7665 "Object Specification") stand
//! at (329, 336) and (329, 356), 199 by 19, the first checked when the frozen byte (`+0x80`) is
//! set (`UpdateControlsFromData` 005822ec checks `+0x3c` or `+0x40`). The Min and Max labels
//! (strings 0x7669 and 0x766a) lie at (329, 398) and (429, 398), 74 wide, each with an edit box
//! of five digits 50 wide at (341, 415) and (441, 415) (two below the label's foot, the box a
//! font's height plus six high); the Dynamic check box (0x766b) at (379, 377), 99 by 19. The
//! right column, x 589, 200 wide: the Owner label (0x7666) at y 290 and its player combo box
//! below it, then the Family label (0x503a) and combo (the filter, `+0x70`), the Class label
//! (0x7667) and combo (the unit type, `+0x7c`) and the "Use Object" label (0x76a7) and combo (the
//! parent, `+0x94`), each label three below the box above and each box one below its label;
//! the radio button "Select On Map" instead shows the "Unit Selected List" label (0x7672) at
//! (589, 290) over the list box of the chosen units. The tests lie below y 448 in three
//! columns, each a `UITriStateCheckBox` (`SetCheckState` 1007dada, `CycleCheck` 1007dca3:
//! clear, ticked, crossed, in turn) with its controls: In Area (4, 448), 99 wide, and its area
//! combo (114, 448) 270 wide; the proximity box (4, 484), 21 wide, with no caption, its mode
//! combo (27, 484) 79 wide and object combo (114, 484) 269 wide; Has Attribute (4, 520), 109 wide,
//! its attribute combo (4, 540) 224 wide, the Min and Max labels at (243, 520) and (293, 520),
//! 44 wide and 19 high, with edit boxes 44 by 19 a pixel below their feet (y 540), and a "%" label at (343, 520), 19 square, over
//! its check box (343, 540); Visible By (404, 448), 99 wide, with its players combo (508, 448),
//! 150 wide; Has State (404, 484) with its goal combo (508, 484), 149 wide; Selected By
//! (404, 520) with its players combo (508, 520), 150 wide. Each test's controls are enabled
//! with its box (`FUN_00582c2a`).
//!
//! **The font and the boxes [sure].** The page's font is the
//! screen's (`EESETriggerScreen` 0056b75e is made with `DAT_009197bc`, "gFontArial14": Arial,
//! `FindOrCreateFont` with the size 14), and a label is that font's height less one high, an edit
//! box its height and six (`param_2 + 0x2c`, which `GEFont::GEFont` 1002711c sets from
//! `GetTextMetricsA`'s `tmHeight`). Arial at 14 pixels is 16 high under GDI (its ascent 1854 and
//! descent 434 of 2048 units, rounded up: 13 and 3, as Arial's own `OS/2` table has them,
//! `usWinAscent` and `usWinDescent`), so a label is 15 high and an edit box 22. A combo box or a
//! check box is 19 high (`_DAT_0082d3e0`): the constructor gives each its rectangle, and the
//! wrapper the trigger page's combos use (`FUN_005859ff`) builds it as the point's y plus 19 and
//! its width less one **[sure]**.
//!
//! **The radio group's controls [sure, read from `FUN_0058196e`, `FUN_00582ce9` and
//! `FUN_00582247`].** The object page's mode is the byte `+0xdc` (the frozen byte). With it clear
//! (Object Specification) `FUN_0058196e` shows the Owner label and combo box (`+0x64`, `+0x68`),
//! the unit type's and class filter's labels and combo boxes (`+0x78`, `+0x7c`, `+0x6c`, `+0x70`),
//! the parent's (`+0x74`, `+0x94`), the Min and Max labels and edit boxes (`+0x50`, `+0x54`,
//! `+0x58`, `+0x5c`) and the Dynamic check box (`+0x60`), and hides the units list (`+0x48`) and
//! its label (`+0x44`); with it set (Select On Map) it does the opposite. The page opens with
//! every one of them hidden (`FUN_00582247`) and the radios shown (`FUN_00582ce9`), which then
//! calls it. The tests below y 448 show with either. A test whose box is clear shows its
//! controls as plain text, not pressable (`FUN_00582c2a`).

use super::{
    Choice, Field, Kind, Press, Text, clip, label, rect, selected_units_list, shown, text_of,
    value, widget,
};
use crate::editor::combos::TechLists;
use crate::editor::panel::{Control, Widget};
use crate::editor::triggers::Lists;
use crate::editor::triggers::{Pool, latin};
use view::layout::Rectangle;

/// A label's height (the 16-pixel font less one) and an edit box's (the font plus six).
const LABEL_HEIGHT: f32 = 15.0;
const EDIT_HEIGHT: f32 = 22.0;
/// The name's edit box: made with the smaller font, `DAT_009197b4` (Arial at 10 pixels, 13 high
/// under GDI by the same rounding), so its height is that and five (`font + 6 - 1` to the foot)
/// **[sure: the font table gives 13 at 10 pixels]**.
pub(super) const NAME_HEIGHT: f32 = 18.0;
/// A check box's, a combo box's and a radio button's height (`_DAT_0082d3e0`).
const BOX: f32 = 19.0;

/// Where a field's control lies: its rectangle, and the label above it with its caption.
struct Place {
    field: Field,
    at: (f32, f32),
    size: (f32, f32),
    label: Option<(&'static str, f32)>,
    /// The test whose box enables the control; none for a control always enabled.
    gate: Option<Field>,
}

const fn place(field: Field, at: (f32, f32), size: (f32, f32)) -> Place {
    Place { field, at, size, label: None, gate: None }
}

/// The fields of the page's controls.
pub(super) fn fields() -> impl Iterator<Item = Field> {
    places().into_iter().map(|place| place.field)
}

/// The object page's controls, from the constructor's rectangles (see the module's text).
/// The `label` is the label's caption and its width; its top is the control's `at.1` less the
/// label's height and a pixel, or two for an edit box, where the label is the first line.
fn places() -> [Place; 24] {
    use Field as F;
    let counted = |field, label_x: f32, caption| Place {
        label: Some((caption, 74.0)),
        ..place(field, (label_x + 12.0, 415.0), (50.0, EDIT_HEIGHT))
    };
    let ranged = |field, x: f32, caption| Place {
        label: Some((caption, 44.0)),
        gate: Some(F::AttributeTest),
        ..place(field, (x, 540.0), (44.0, BOX))
    };
    let filter = |field, y: f32, caption| Place {
        label: Some((caption, 200.0)),
        ..place(field, (589.0, y), (200.0, BOX))
    };
    let tested = |field, gate, at: (f32, f32), width| Place {
        gate: Some(gate),
        ..place(field, at, (width, BOX))
    };
    [
        place(F::Dynamic, (379.0, 377.0), (99.0, BOX)),
        counted(F::CountMin, 329.0, "Min"),
        counted(F::CountMax, 429.0, "Max"),
        filter(F::Owner, 306.0, "Owner"),
        filter(F::TypeFilter, 344.0, "Family"),
        filter(F::UnitType, 382.0, "Class"),
        filter(F::Parent, 420.0, "Use Object"),
        place(F::AreaTest, (4.0, 448.0), (99.0, BOX)),
        tested(F::ObjectArea, F::AreaTest, (114.0, 448.0), 270.0),
        place(F::ProximityTest, (4.0, 484.0), (21.0, BOX)),
        // `FUN_00582c2a` enables only the object combo (`+0x90`) with the proximity box (id
        // 0x848); the mode combo (`+0x8c`) is always enabled.
        place(F::ProximityMode, (27.0, 484.0), (79.0, BOX)),
        tested(F::ProximityObject, F::ProximityTest, (114.0, 484.0), 269.0),
        place(F::AttributeTest, (4.0, 520.0), (109.0, BOX)),
        tested(F::TestedAttribute, F::AttributeTest, (4.0, 540.0), 224.0),
        ranged(F::AttributeLow, 243.0, "Min"),
        ranged(F::AttributeHigh, 293.0, "Max"),
        Place {
            label: Some(("%", 19.0)),
            gate: Some(F::AttributeTest),
            ..place(F::AttributeFlag, (343.0, 540.0), (BOX, BOX))
        },
        place(F::RelationTest, (404.0, 448.0), (99.0, BOX)),
        tested(F::RelationPlayers, F::RelationTest, (508.0, 448.0), 150.0),
        place(F::GoalTest, (404.0, 484.0), (99.0, BOX)),
        tested(F::GoalType, F::GoalTest, (508.0, 484.0), 149.0),
        place(F::SelectedByTest, (404.0, 520.0), (99.0, BOX)),
        tested(F::SelectedByPlayers, F::SelectedByTest, (508.0, 520.0), 150.0),
        place(F::Frozen, (329.0, 336.0), (199.0, BOX)),
    ]
}

/// The rectangle of the control for `field` on the page, none for a field the page lacks.
#[cfg(test)]
fn rectangle_of(field: Field) -> Option<Rectangle> {
    let found = places().into_iter().find(|p| p.field == field)?;
    let r = rect(found.at.0, found.at.1, found.size.0, found.size.1);
    assert!(r.right > r.left && r.bottom > r.top, "a rectangle with area");
    Some(r)
}

/// Where the list of the chosen units lies: under its label at the right column's top.
const UNITS_AT: (f32, f32) = (589.0, 306.0);
/// The width of the right column and of the units list.
const COLUMN: f32 = 200.0;

/// The Name label (string 0x7663) at (329, 290) and the name's edit box under it at (329, 312),
/// 249 wide, which every page of the trigger screen has (`EESETriggerScreen::EESETriggerScreen`
/// 0056b75e: the label's rectangle 329 to 578, the box from y 312), pressed to type the name.
pub(super) fn name_box(
    lists: &Lists<'_>,
    (pool, at): (Pool, usize),
    choice: &Choice,
    all: &mut Vec<Control>,
) {
    let typed = choice.typing.as_ref().filter(|(t, _)| *t == Text::Name);
    let now = typed.map_or_else(
        || clip(&latin(text_of(lists, pool, at, Text::Name))),
        |(_, typed)| format!("{typed}_"),
    );
    all.push(label(329.0, 290.0, "Name"));
    let r = rect(329.0, 312.0, 249.0, NAME_HEIGHT);
    all.push(widget(r, &now, Press::Type(Text::Name), (Widget::EditBox, typed.is_some())));
    assert!(r.right <= 578.0, "the box ends at the label's right");
}

/// The page's controls for object `at`, with the rectangle of the combo box whose list is open.
/// `names` are the chosen units' class names.
pub(super) fn controls(
    lists: &mut Lists<'_>,
    at: usize,
    (choice, techs): (&Choice, &TechLists),
    names: &[String],
    all: &mut Vec<Control>,
) -> Option<Rectangle> {
    let frozen = value(lists, at, Field::Frozen).is_some_and(|v| v != 0);
    let mut opened = None;
    radios(frozen, all);
    for p in places() {
        // `FUN_0058196e` (the radio group's visibility, byte `+0xdc`): Object Specification
        // shows the owner, class filter, unit type and parent combo boxes, the Min and Max
        // labels and edit boxes and the Dynamic box; Select On Map hides all of them for the
        // units list and its label.
        let filters = matches!(
            p.field,
            Field::Owner
                | Field::TypeFilter
                | Field::UnitType
                | Field::Parent
                | Field::CountMin
                | Field::CountMax
                | Field::Dynamic
        );
        if p.field == Field::Frozen || (frozen && filters) {
            continue;
        }
        let enabled = p.gate.is_none_or(|gate| value(lists, at, gate).is_some_and(|v| v != 0));
        if let Some((caption, _)) = p.label {
            all.push(label(p.at.0, p.at.1 - LABEL_HEIGHT - label_gap(p.field), caption));
        }
        let r = rect(p.at.0, p.at.1, p.size.0, p.size.1);
        let open = choice.open.is_some_and(|(open, _)| open == p.field);
        let (caption, kind) = p.field.spec(0, 0);
        let text = shown(lists, at, p.field, techs);
        let state = value(lists, at, p.field).unwrap_or(0);
        if !enabled {
            // The original disables the controls of a clear test: its text stays, unpressable.
            all.push(label(p.at.0 + 3.0, p.at.1 + 1.0, &text));
            continue;
        }
        let press = Press::Field(p.field, 1);
        match kind {
            Kind::Tri => {
                let (kind, on) = match state {
                    0 => (Widget::CheckBox, false),
                    1 => (Widget::CheckBox, true),
                    _ => (Widget::CrossBox, true),
                };
                all.push(widget(r, caption, press, (kind, on)));
            }
            Kind::Toggle => {
                all.push(widget(r, caption, press, (Widget::CheckBox, state != 0)));
            }
            Kind::Number(..) => {
                let typed = choice.typing.as_ref().filter(|(t, _)| *t == Text::Number(p.field));
                let now = typed.map_or(text, |(_, t)| format!("{t}_"));
                let press = Press::Type(Text::Number(p.field));
                all.push(widget(r, &now, press, (Widget::EditBox, typed.is_some())));
            }
            _ => {
                opened = opened.or(open.then_some(r));
                all.push(widget(r, &text, Press::Open(p.field), (Widget::ComboBox, open)));
            }
        }
    }
    if frozen {
        units(names, choice, all);
    }
    assert!(all.len() > 5, "the page's controls");
    opened
}

/// How far a label's foot is above its control's top: a pixel, two where the control is an
/// edit box (the constructor's `+ 1.0` and `+ 2.0`).
const fn label_gap(field: Field) -> f32 {
    match field {
        Field::CountMin | Field::CountMax => 2.0,
        // The "%" label is 19 high, so it starts 19 and a pixel above its box.
        Field::AttributeFlag | Field::AttributeLow | Field::AttributeHigh => 5.0,
        _ => 1.0,
    }
}

/// The two radio buttons: Select On Map checked while the object is its chosen units.
fn radios(frozen: bool, all: &mut Vec<Control>) {
    let at = |y: f32| rect(329.0, y, 199.0, BOX);
    all.push(widget(
        at(336.0),
        "Select On Map",
        Press::Field(Field::Frozen, i32::from(!frozen)),
        (Widget::RadioButton, frozen),
    ));
    all.push(widget(
        at(356.0),
        "Object Specification",
        Press::Field(Field::Frozen, i32::from(frozen)),
        (Widget::RadioButton, !frozen),
    ));
    assert!(all.len() >= 2, "two radio buttons");
}

/// The "Unit Selected List" label (0x7672) at the column's top and the list box of the units
/// chosen below it, down to the foot of the count's edit boxes.
fn units(names: &[String], choice: &Choice, all: &mut Vec<Control>) {
    all.push(label(UNITS_AT.0, 290.0, "Unit Selected List"));
    selected_units_list(names, choice, (UNITS_AT, COLUMN), all);
    assert!(!all.is_empty(), "the label at least");
}

#[cfg(test)]
mod tests {
    use super::{Field, places, rectangle_of};

    /// Checks the page's rectangles against the constructor's (read from 0057ed81 with the
    /// floats at 0082ed48 = 199, 0082d3e0 = 19, 0082d638 = 99, 0082d86c = 74, 0082eb1c = 270,
    /// 0082eb18 = 21, 0082e2bc = 79, 0082eb14 = 269, 0082e2b8 = 224, 0082eb10 = 109 and
    /// 0082d518 = 149): a few anchors, and that no two controls of a column overlap.
    #[test]
    fn the_object_page_keeps_the_constructors_rectangles() {
        let area = rectangle_of(Field::AreaTest).expect("In Area");
        assert_eq!((area.left, area.top, area.right, area.bottom), (4.0, 448.0, 103.0, 467.0));
        let goal = rectangle_of(Field::GoalType).expect("the goal combo");
        assert_eq!((goal.left, goal.top, goal.right), (508.0, 484.0, 657.0));
        let high = rectangle_of(Field::AttributeHigh).expect("Max");
        assert_eq!((high.left, high.top, high.right), (293.0, 540.0, 337.0));
        let all = places();
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                let (ra, rb) = (
                    rectangle_of(a.field).expect("a rectangle"),
                    rectangle_of(b.field).expect("a rectangle"),
                );
                let apart = ra.right <= rb.left
                    || rb.right <= ra.left
                    || ra.bottom <= rb.top
                    || rb.bottom <= ra.top;
                // The filters share the column's top with the units list, not with each other.
                assert!(apart, "{:?} and {:?} overlap", a.field, b.field);
            }
        }
    }
}
