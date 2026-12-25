//! The condition page's and the effect page's own controls at the rectangles of their
//! constructors (`EESETSCondition::EESETSCondition` 0056ea99 and `EESETSEffect::EESETSEffect`
//! 00572a2a): the name every page has, and the type's label and combo box.
//!
//! **The original [sure, read from the two constructors; floats from `Empire Earth.exe`;
//! strings from `Language.dll`].** Each page makes one label, "Type Of Condition" (0x7682, id
//! 0x8fc) or "Type Of Effect" (0x7690, id 0x960), at (329, 336) to (528, 355), 199 by 19, and
//! under it, 4 below its foot (`_DAT_00825988`), a combo box of the six kinds (0x8fd or 0x961;
//! the conditions' strings 0x7274 to 0x7279, the effects' 0x7289 to 0x728e) at (329, 359), 199
//! wide and 19 high (the combo takes the rectangle given it, `UIComboBox::UIComboBox` 10065bda).
//! Whatever the chosen type needs is made by a sub-screen of its own (`EESETSCT*` and
//! `EESETSET*`, each with its `ShowControls`) below y 448.
//!
//! **The sliders [sure, read from `EESETSETSetAIAttribute::ShowControls` 0057cd55,
//! `ShowAttributeRanges` 0057d409 and `EESETSETGameStartCinematic::ShowControls` 00575e77].** The
//! Set AI Variable effect's label "Attribute" (0x7695) lies at (405, 473) to (605, 493) over its
//! combo box at (405, 498). Its three slider groups each stand in a 125 wide column, 20 high:
//! a caption (0x5059 "Set Int Value 1", 0x505a "Set Int Value 2", 0x505b "Set Float Value") at
//! (x, 524) to (x + 125, 544) with the range, "%d:%d" (008ad9d0), in a 49 wide label
//! (`_DAT_0082544c`) after it; the slider under the caption at (x, 545) to (x + 125, 565) and
//! the value in a 49 wide label after the slider, x being 10, 220 and 405 (`_DAT_00825ad0`,
//! `0082e4f8`, `0082e53c`), a group with equal bounds hidden. The attribute's help string is the
//! controls' hover text (`+0x8c`), not a caption. The start cinematic's "Game Speed" (0x7bd4)
//! label lies at (220, 473) to (320, 493), the slider (range 0 to 29, 0x1d) at (220, 498), and the
//! speed's label under it, 40 wide, 40 from the slider's left and 5 below its foot.
//!
//! The type's own fields lie at their sub-screens' rectangles (`sub_screens`, `effect_forms`).

use super::{Choice, Field, Press, Text, ai_ranges, button, label, rect, shown, slide, widget};
use crate::editor::combos::TechLists;
use crate::editor::panel::{Control, Side, Widget};
use crate::editor::triggers::{Lists, Pool};
use view::layout::Rectangle;

/// The label's and the combo box's left and width, the label's top, and the combo box's top
/// (the label's foot, 355, and 4).
const TYPE_AT: (f32, f32, f32, f32) = (329.0, 336.0, 199.0, 359.0);
/// The height of the label and of the combo box.
const HEIGHT: f32 = 19.0;

/// Whether `row` of the form is drawn by this module or by the object and area pages instead
/// of in the form's columns: the name of every page, an area's kind, a condition's type and an
/// effect's category.
pub(super) fn placed(pool: Pool, row: Result<Field, Text>) -> bool {
    let placed = match row {
        Err(Text::Name) => pool != Pool::Object && pool != Pool::Trigger,
        Ok(Field::AreaKind) => pool == Pool::Area,
        Ok(Field::ConditionKind) => pool == Pool::Condition,
        Ok(Field::Category) => pool == Pool::Effect,
        Ok(
            Field::AiVariable
            | Field::AiFirstRange
            | Field::AiSecondRange
            | Field::AiFraction
            | Field::CinematicSpeed,
        ) => pool == Pool::Effect,
        _ => false,
    };
    assert!(!placed || pool != Pool::Object, "the object page lays itself out");
    placed
}

/// The page's name and its type's combo box, with the combo box's rectangle when its list is
/// open. Nothing for a pool without a type.
pub(super) fn controls(
    lists: &mut Lists<'_>,
    (pool, at): (Pool, usize),
    (choice, techs): (&Choice, &TechLists),
    all: &mut Vec<Control>,
) -> Option<Rectangle> {
    let field = match pool {
        Pool::Condition => Field::ConditionKind,
        Pool::Effect => Field::Category,
        _ => return None,
    };
    super::object_page::name_box(lists, (pool, at), choice, all);
    let (caption, _) = field.spec(0, 0);
    all.push(label(TYPE_AT.0, TYPE_AT.1, caption));
    let r = rect(TYPE_AT.0, TYPE_AT.3, TYPE_AT.2, HEIGHT);
    let open = choice.open.is_some_and(|(open, _)| open == field);
    let text = shown(lists, at, field, techs);
    all.push(widget(r, &text, Press::Open(field), (Widget::ComboBox, open)));
    assert!(r.top >= TYPE_AT.1 + HEIGHT, "the combo box under the label");
    open.then_some(r)
}

/// The Set AI Variable's slider columns: left, right and caption (strings 0x5059 to 0x505b).
const GROUPS: [(f32, f32, &str); 3] = [
    (10.0, 135.0, "Set Int Value 1"),
    (220.0, 345.0, "Set Int Value 2"),
    (405.0, 530.0, "Set Float Value"),
];
/// The height of a slider and its labels.
const SLIDER_HEIGHT: f32 = 20.0;
/// The width of the range label and of the value label beside a slider (`_DAT_0082544c`).
const SIDE_WIDTH: f32 = 49.0;

/// A label at `(x, y)` of `width`, its text at `side` of it.
fn wide((x, y, width): (f32, f32, f32), text: &str, side: Side) -> Control {
    assert!(width > 0.0, "a label with a width");
    assert!(y + SLIDER_HEIGHT <= crate::editor::panel::DESIGN.1, "on the design");
    Control { rect: rect(x, y, width, SLIDER_HEIGHT), side, ..label(x, y, text) }
}

/// The effect page's attribute combo box and sliders, with the combo box's rectangle when its
/// list is open.
pub(super) fn sliders(
    lists: &mut Lists<'_>,
    at: usize,
    (choice, techs): (&Choice, &TechLists),
    all: &mut Vec<Control>,
) -> Option<Rectangle> {
    let effect = lists.effects.get(at)?;
    let category = effect.words.category;
    let kind = super::effect_kind(lists, at);
    if category == 5 && kind == 4 {
        all.push(wide((220.0, 473.0, 100.0), "Game Speed", Side::Middle));
        let field = Field::CinematicSpeed;
        let thumb = slide(lists, at, field, (techs, choice))?;
        let mut track =
            button(rect(220.0, 498.0, 99.0, HEIGHT), "", Press::Slide(field, thumb.at), false);
        track.slider = Some(thumb);
        all.push(track);
        let speed = shown(lists, at, field, techs);
        all.push(wide((260.0, 522.0, 40.0), &speed, Side::Middle));
        return None;
    }
    if category != 6 || kind != 5 {
        return None;
    }
    all.push(label(405.0, 473.0, "Attribute"));
    let r = rect(405.0, 498.0, 200.0, HEIGHT);
    let open = choice.open.is_some_and(|(open, _)| open == Field::AiVariable);
    let text = shown(lists, at, Field::AiVariable, techs);
    all.push(widget(r, &text, Press::Open(Field::AiVariable), (Widget::ComboBox, open)));
    let fields = [Field::AiFirstRange, Field::AiSecondRange, Field::AiFraction];
    for (group, ((left, right, caption), field)) in GROUPS.into_iter().zip(fields).enumerate() {
        let Some(shown_group) = ai_ranges(lists, at, techs).and_then(|r| r.groups[group].as_ref())
        else {
            continue;
        };
        let range = shown_group.label.clone();
        let Some(thumb) = slide(lists, at, field, (techs, choice)) else { continue };
        all.push(label(left, 524.0, caption));
        all.push(wide((right + 1.0, 524.0, SIDE_WIDTH), &range, Side::Right));
        let mut track = button(
            rect(left, 545.0, right - left, SLIDER_HEIGHT),
            "",
            Press::Slide(field, thumb.at),
            false,
        );
        track.slider = Some(thumb);
        all.push(track);
        let value = shown(lists, at, field, techs);
        all.push(wide((right + 1.0, 545.0, SIDE_WIDTH), &value, Side::Right));
    }
    assert!(SIDE_WIDTH + GROUPS[2].1 < crate::editor::panel::DESIGN.0, "on the design");
    open.then_some(r)
}

#[cfg(test)]
mod tests {
    use super::{HEIGHT, TYPE_AT, controls, sliders};
    use crate::editor::ai_ranges::Ranges;
    use crate::editor::combos::TechLists;
    use crate::editor::panel::{Action, Control};
    use crate::editor::trigger_form::{Choice, Press};
    use crate::editor::triggers::{Lists, Pool, empty_chunk, new_effect};

    fn at(c: &Control) -> (f32, f32, f32, f32) {
        (c.rect.left, c.rect.top, c.rect.right, c.rect.bottom)
    }

    /// The rectangles are the constructors' (0056ea99, 00572a2a): the label from the floats
    /// 0x43a48000 = 329 to 0x44040000 = 528 and 0x43a80000 = 336 to 0x43b18000 = 355, and the
    /// combo box under it at the label's foot and `_DAT_00825988` = 4.
    #[test]
    fn the_type_label_and_combo_keep_the_constructors_rectangles() {
        assert_eq!(
            (TYPE_AT.0, TYPE_AT.1, TYPE_AT.0 + TYPE_AT.2, TYPE_AT.1 + HEIGHT),
            (329.0, 336.0, 528.0, 355.0)
        );
        assert_eq!(TYPE_AT.3, 355.0 + 4.0);
    }

    /// A condition page draws its name at (329, 290) and (329, 312) and the type's label and
    /// combo box at the constructors' rectangles, the combo box 199 by 19 at (329, 359).
    #[test]
    fn a_condition_page_draws_its_name_and_type_at_the_constructors_rectangles() {
        let chunk = empty_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        assert!(lists.add(Pool::Condition, b"c"), "a condition");
        let mut all = Vec::new();
        let techs = TechLists::default();
        let opened =
            controls(&mut lists, (Pool::Condition, 0), (&Choice::default(), &techs), &mut all);
        assert!(opened.is_none(), "no list is open");
        let combo =
            all.iter().find(|c| matches!(c.action, Some(Action::Trigger(Press::Open(_))))).unwrap();
        assert_eq!(at(combo), (329.0, 359.0, 528.0, 378.0));
        let label = all.iter().find(|c| c.text == "Type Of Condition").unwrap();
        assert_eq!((label.rect.left, label.rect.top), (329.0, 336.0));
        let name =
            all.iter().find(|c| matches!(c.action, Some(Action::Trigger(Press::Type(_))))).unwrap();
        assert_eq!(at(name), (329.0, 312.0, 578.0, 330.0), "the name's box under its label");
    }

    /// The Set AI Variable's groups are `ShowControls`' (0057cd55): captions at (10, 524), (220,
    /// 524) and (405, 524), sliders 125 by 20 under them at y 545, the range and value labels
    /// 1 after their right edges, and the attribute's combo box at (405, 498).
    #[test]
    fn the_ai_variables_sliders_keep_the_constructors_rectangles() {
        let chunk = empty_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        let mut effect = new_effect(1, b"ai");
        (effect.words.category, effect.ai_kind, effect.field_e8) = (6, 5, 9);
        lists.effects.push(effect);
        let mut record = [0i32; 14];
        (record[2], record[3], record[9], record[10], record[11]) = (1, 5, 3, 10, 4);
        let mut techs = TechLists::default();
        techs.ranges.push(Ranges::new(9, &record, "Help"));
        let mut all = Vec::new();
        sliders(&mut lists, 0, (&Choice::default(), &techs), &mut all);
        let tracks: Vec<_> = all.iter().filter(|c| c.slider.is_some()).map(at).collect();
        assert_eq!(
            tracks,
            [(10.0, 545.0, 135.0, 565.0), (405.0, 545.0, 530.0, 565.0)],
            "equal bounds hide the second"
        );
        let caption = all.iter().find(|c| c.text == "Set Int Value 1").unwrap();
        assert_eq!((caption.rect.left, caption.rect.top), (10.0, 524.0));
        let range = all.iter().find(|c| c.text == "1:5").unwrap();
        assert_eq!((range.rect.left, range.rect.top), (136.0, 524.0));
        let combo =
            all.iter().find(|c| matches!(c.action, Some(Action::Trigger(Press::Open(_))))).unwrap();
        assert_eq!(at(combo), (405.0, 498.0, 605.0, 517.0));
    }
}
