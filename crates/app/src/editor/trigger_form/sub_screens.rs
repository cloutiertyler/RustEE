//! The condition sub-screens' controls at the rectangles of their `ShowControls`
//! (`EESETSCTPlayerResource` 00571234, `EESETSCTDiplomacy` 0056f8f5, `EESETSCTGame` 0056fdc1,
//! `EESETSCTPlayerResearch` 005706b5, `EESETSCTTriggerAttribute` 00571903 and
//! `EESETSCTChatMessage` 0056f729), placed under the condition page's own label and type combo
//! box.
//!
//! **The original [sure for the positions, read from the two functions and the page's controls
//! made once by `FUN_0056e14f`; floats from `Empire Earth.exe`, strings from `Language.dll`;
//! the combo boxes' widths from `UIComboBox::ChangeWidth` 10066226].** A rectangle is stored
//! bottom, left, right, top, and a control is placed by the right or bottom edge of the one before it plus a constant. The
//! page makes its controls once and every sub-screen moves and shows the ones it needs: labels
//! 149 by 19 (`_DAT_0082d518`, `_DAT_0082d3e0`), edit boxes 59 wide (`_DAT_0082dffc`), combo
//! boxes 290 wide, player combo boxes 150 wide, radio buttons 149 by 19, and each form's
//! `ShowControls` sets the width of a combo box by the number it passes (`UIComboBox::ChangeWidth`
//! makes the right edge the left plus the number) and of a check box (`UICheckBox::ChangeWidth`).
//!
//! - **Player Attribute** (condition type 2; heading 0x767b "Player Attribute Condition Details"):
//!   the heading at (4, 448), 300 by 20. Ten below it, the players' combo box at (4, 478), 150
//!   wide, then the label "'s" (0x767e) at (156, 478), 10 by 20, the attribute's combo box 2 on
//!   at (168, 478), 125 wide, the comparison's, 5 on at (298, 478), 50 wide, and the radio
//!   buttons "Use Amount" (0x7681) at (353, 478) and "Use Player Attribute" (0x7680) 5 below it,
//!   (353, 502), each 149 wide. Five right of the first radio button (507, 478) lies the amount's
//!   edit box, 59 wide, or the other players' combo box, 150 wide, at the same place; under
//!   it, 5 below, at (507, 502), the other attribute's combo box, 125 wide.
//! - **Diplomacy** (type 5; heading 0x7686): the heading at (4, 448), 300 by 20; the label
//!   "Player" (0x502b) at (4, 476), 150 by 20; the players' combo box at (4, 498), 150 wide; the
//!   label "Diplomacy Towards" (0x7687) at (164, 476), 323 by 20; the other players' combo box at
//!   (164, 498); the label "is" (0x7688) at (316, 498), 20 by 20; and the stance's combo box
//!   ("Allied", "Enemy"), 150 wide, 2 on from the label, at (338, 498).
//! - **Game** (type 6): see `game`. **Player Research** (3), **Trigger Attribute** (4) and **Chat
//!   Message** (7) are in `parts`; `notes/scenario-editor.md` 5.0.3 lists every rectangle.

use super::{
    Choice, Field, Kind, Press, Text, button, clip, label, rect, shown, slide, text_of, widget,
};
use crate::editor::combos::TechLists;
use crate::editor::panel::{Control, Side, Widget};
use crate::editor::triggers::{Lists, Pool};
use view::controls::ListBox;
use view::layout::Rectangle;

/// A control's height (`_DAT_0082d3e0` 19) and a label's, a pixel more.
const BOX: f32 = 19.0;
const LABEL: f32 = 20.0;

/// A label at `(x, y)` of `width` by 20, its text at the left (`HideControls` sets every label
/// back to alignment 0) unless the form's `ShowControls` sets another.
pub(super) struct Say {
    text: String,
    at: (f32, f32),
    width: f32,
    side: Side,
}

impl Say {
    /// The label with its text centred (alignment 1).
    pub(super) fn centred(self) -> Say {
        Say { side: Side::Middle, ..self }
    }

    /// The label with its text at the right (alignment 2).
    pub(super) fn righted(self) -> Say {
        Say { side: Side::Right, ..self }
    }
}

pub(super) fn say(text: &str, at: (f32, f32), width: f32) -> Say {
    Say { text: text.to_owned(), at, width, side: Side::Left }
}

/// What a control of the sub-screen is.
pub(super) enum Look {
    /// The field's own widget: an edit box for a number, else a combo box.
    Field(Field),
    /// A radio button: the field, its caption, and whether it is the one chosen.
    Radio(Field, &'static str, bool),
    /// A check box on a toggle field, with its caption.
    Check(Field, &'static str),
    /// A slider over a field, and the label after it that shows the value.
    Slider(Field),
    /// A slider over a field, alone.
    Track(Field),
    /// A label that shows a field's value, and its alignment.
    Shown(Field, Side),
    /// A radio button of a pair over a toggle field: its caption, and the state it stands for.
    Pick(Field, &'static str, bool),
    /// An edit box over one of the record's texts.
    Text(Text),
    /// A list box of the lines a field lists, a press on one choosing it.
    Lines(Field),
}

/// A control at `(x, y)` of `width` by `height`.
pub(super) struct Put {
    pub(super) look: Look,
    pub(super) at: (f32, f32),
    pub(super) width: f32,
    pub(super) height: f32,
}

pub(super) fn put(look: Look, at: (f32, f32), width: f32) -> Put {
    Put { look, at, width, height: BOX }
}

/// The labels and controls of condition `at` when its type has a sub-screen laid out here.
fn parts(lists: &Lists<'_>, at: usize) -> Option<(Vec<Say>, Vec<Put>)> {
    let c = lists.conditions.get(at)?;
    let (says, puts) = match c.kind {
        2 => player_attribute(c.compare_players != 0),
        3 => (
            vec![
                say("Player Condition Details", (4.0, 448.0), 300.0),
                say("Has Researched", (164.0, 478.0), 200.0),
            ],
            vec![
                put(Look::Field(Field::Players), (4.0, 478.0), 150.0),
                put(Look::Field(Field::EpochOrTech), (164.0, 508.0), 250.0),
            ],
        ),
        4 => (
            vec![
                say("Trigger Condition Attributes", (4.0, 448.0), 300.0),
                say("The Trigger", (14.0, 473.0), 290.0),
            ],
            vec![
                put(Look::Field(Field::ConditionTrigger), (14.0, 498.0), 290.0),
                put(Look::Check(Field::TestActive, "Is On"), (314.0, 498.0), 100.0),
                put(Look::Check(Field::TestFired, "Has Fired"), (314.0, 527.0), 100.0),
            ],
        ),
        5 => (
            vec![
                say("Diplomacy Condition Details", (4.0, 448.0), 300.0),
                say("Player", (4.0, 476.0), 150.0),
                say("Diplomacy Towards", (164.0, 476.0), 323.0).centred(),
                say("is", (316.0, 498.0), 20.0).centred(),
            ],
            vec![
                put(Look::Field(Field::Players), (4.0, 498.0), 150.0),
                put(Look::Field(Field::OtherPlayers), (164.0, 498.0), 150.0),
                put(Look::Field(Field::Stance), (338.0, 498.0), 150.0),
            ],
        ),
        6 => game(),
        7 => (
            vec![say("Chat", (4.0, 448.0), 300.0)],
            vec![Put { height: LABEL, ..put(Look::Text(Text::Chat), (14.0, 473.0), 290.0) }],
        ),
        _ => return None,
    };
    assert!(!says.is_empty() && !puts.is_empty(), "a heading and controls");
    Some((says, puts))
}

/// The Player Attribute form (`EESETSCTPlayerResource::ShowControls` 00571234).
fn player_attribute(other: bool) -> (Vec<Say>, Vec<Put>) {
    let says = vec![
        say("Player Attribute Condition Details", (4.0, 448.0), 300.0),
        say("'s", (156.0, 478.0), 10.0).centred(),
    ];
    let radio =
        |at, caption, chosen| put(Look::Radio(Field::ComparePlayers, caption, chosen), at, 149.0);
    let mut puts = vec![
        put(Look::Field(Field::Players), (4.0, 478.0), 150.0),
        put(Look::Field(Field::Attribute), (168.0, 478.0), 125.0),
        put(Look::Field(Field::Comparison), (298.0, 478.0), 50.0),
        radio((353.0, 478.0), "Use Amount", !other),
        radio((353.0, 502.0), "Use Player Attribute", other),
    ];
    if other {
        puts.push(put(Look::Field(Field::OtherPlayers), (507.0, 478.0), 150.0));
        puts.push(put(Look::Field(Field::OtherAttribute), (507.0, 502.0), 125.0));
    } else {
        puts.push(put(Look::Field(Field::Value), (507.0, 478.0), 59.0));
    }
    (says, puts)
}

/// The Game condition's form (`EESETSCTGame::ShowControls` 0056fdc1): three check boxes 200
/// wide in a row at y 478, each with what it tests under it.
fn game() -> (Vec<Say>, Vec<Put>) {
    let says = vec![
        say("Game Condition Details", (4.0, 448.0), 300.0),
        say("Min", (264.0, 500.0), 60.0).centred(),
        say("Max", (334.0, 500.0), 60.0).centred(),
    ];
    let puts = vec![
        put(Look::Check(Field::TestDifficulty, "Difficulty Level at"), (14.0, 478.0), 200.0),
        put(Look::Field(Field::Difficulty), (14.0, 500.0), 200.0),
        put(Look::Check(Field::TestWindow, "Elapsed Time is"), (224.0, 478.0), 200.0),
        put(Look::Field(Field::WindowStart), (264.0, 523.0), 59.0),
        put(Look::Field(Field::WindowEnd), (334.0, 523.0), 59.0),
        put(Look::Check(Field::TestHour, "Hour is at least"), (434.0, 478.0), 200.0),
        put(Look::Slider(Field::HourBound), (494.0, 500.0), 99.0),
    ];
    (says, puts)
}

/// The Player effect's form and its sub-forms (`EESETSETPlayer::ShowControls` 0057a231 and, by
/// the action, `EESETSETPlayerDiplomacy` 0057aa4f, `EESETSETPlayerResource` 0057adde and
/// `EESETSETPlayerCivPoint` 0057a82f): the heading, "Action" over the action's combo, 200 wide
/// (`ChangeWidth(200)`), and "Player" over the page's players' combo, 175 wide (`0xaf`, made by
/// `FUN_00571b93`), then what the action adds. **[sure for the positions; likely that Victory
/// and Defeat add nothing, which the form's other actions' sub-forms not read here leave open]**
fn player_effect(kind: u32) -> (Vec<Say>, Vec<Put>) {
    let mut says = vec![
        say("Player Effect", (4.0, 448.0), 210.0),
        say("Action", (10.0, 473.0), 200.0),
        say("Player", (220.0, 473.0), 175.0),
    ];
    let mut puts = vec![
        put(Look::Field(Field::EffectKind), (10.0, 498.0), 200.0),
        put(Look::Field(Field::EffectPlayers), (220.0, 498.0), 175.0),
    ];
    match kind {
        // Diplomacy: "To" 20 square, the other players' combo, and the stance under it.
        3 => {
            says.push(say("To", (405.0, 498.0), 20.0).centred());
            says.push(say("Player", (435.0, 473.0), 175.0));
            says.push(say("Diplomacy", (435.0, 522.0), 100.0));
            puts.push(put(Look::Field(Field::EffectOtherPlayers), (435.0, 498.0), 175.0));
            puts.push(put(Look::Field(Field::EffectStance), (435.0, 545.0), 100.0));
        }
        // Set-Attribute Level: the attribute's combo 5 right of its label, the operation's under
        // it, "Amount" under that, and the edit box ending where the operation's combo does
        // (`UIControl::GetWidth` of the edit box, 59).
        4 => {
            says.push(say("Attribute", (405.0, 473.0), 75.0));
            says.push(say("Amount", (485.0, 520.0), 75.0));
            puts.push(put(Look::Field(Field::Resource), (485.0, 473.0), 125.0));
            puts.push(put(Look::Field(Field::ResourceOperation), (485.0, 496.0), 165.0));
            puts.push(put(Look::Field(Field::ResourceAmount), (591.0, 520.0), 59.0));
        }
        // Award Civ Points: "Amount" over its edit box.
        6 => {
            says.push(say("Amount", (405.0, 473.0), 75.0));
            puts.push(put(Look::Field(Field::CivilizationPoints), (405.0, 493.0), 59.0));
        }
        _ => {}
    }
    (says, puts)
}

/// The Trigger effect's form (`EESETSETTrigger::ShowControls` 0057e942): the heading, "Trigger"
/// over the trigger's combo at (10, 498) and, 10 right, "State" over the state's combo
/// (On, Off, Fired, Not Fired), both 200 wide.
fn trigger_effect() -> (Vec<Say>, Vec<Put>) {
    let says = vec![
        say("Trigger Effect", (4.0, 448.0), 210.0),
        say("Trigger", (10.0, 473.0), 200.0),
        say("State", (220.0, 473.0), 200.0),
    ];
    let puts = vec![
        put(Look::Field(Field::EffectTrigger), (10.0, 498.0), 200.0),
        put(Look::Field(Field::EffectKind), (220.0, 498.0), 200.0),
    ];
    (says, puts)
}

/// The labels and controls of effect `at` when its form is laid out here.
fn effect_parts(lists: &Lists<'_>, at: usize) -> Option<(Vec<Say>, Vec<Put>)> {
    let words = &lists.effects.get(at)?.words;
    match (words.category, words.player_kind) {
        (2, kind @ (0 | 2 | 3 | 4 | 6)) => Some(player_effect(kind)),
        (3, _) => Some(trigger_effect()),
        _ => super::effect_forms::parts(lists, at),
    }
}

/// Draws the sub-screen of the condition or effect picked, if it has one here: none when it has
/// not, else the rectangle of the combo box whose list is open, if any.
pub(super) fn controls(
    lists: &mut Lists<'_>,
    (pool, at): (Pool, usize),
    (choice, techs): (&Choice, &TechLists),
    all: &mut Vec<Control>,
) -> Option<Option<Rectangle>> {
    let (says, puts) = match pool {
        Pool::Condition => parts(lists, at)?,
        Pool::Effect => effect_parts(lists, at)?,
        _ => return None,
    };
    for say in &says {
        let mut control = label(say.at.0, say.at.1, &say.text);
        control.rect = rect(say.at.0, say.at.1, say.width, LABEL);
        control.side = say.side;
        all.push(control);
    }
    let mut opened = None;
    for put in &puts {
        let r = rect(put.at.0, put.at.1, put.width, put.height);
        match put.look {
            Look::Radio(field, caption, chosen) => {
                // A radio button already chosen does nothing (`UIRadioButton::Check` 10079670).
                let press = Press::Field(field, i32::from(!chosen));
                all.push(widget(r, caption, press, (Widget::RadioButton, chosen)));
            }
            Look::Check(field, caption) => {
                let on = shown(lists, at, field, techs) == "On";
                all.push(widget(r, caption, Press::Field(field, 1), (Widget::CheckBox, on)));
            }
            Look::Pick(field, caption, when) => {
                let chosen = (shown(lists, at, field, techs) == "On") == when;
                let press = Press::Field(field, i32::from(!chosen));
                all.push(widget(r, caption, press, (Widget::RadioButton, chosen)));
            }
            Look::Track(field) => {
                let Some(thumb) = slide(lists, at, field, (techs, choice)) else { continue };
                let mut track = button(r, "", Press::Slide(field, thumb.at), false);
                track.slider = Some(thumb);
                all.push(track);
            }
            Look::Shown(field, side) => {
                let mut value = label(r.left, r.top, &shown(lists, at, field, techs));
                (value.rect, value.side) = (r, side);
                all.push(value);
            }
            Look::Slider(field) => {
                let Some(thumb) = slide(lists, at, field, (techs, choice)) else { continue };
                let mut track = button(r, "", Press::Slide(field, thumb.at), false);
                track.slider = Some(thumb);
                all.push(track);
                // The label after it shows the value, `"%2.0f"` (`FUN_00570498`), 2 on from its
                // right edge and 20 square.
                let mut shown_value = label(r.right + 2.0, r.top, &format!("{:2}", thumb.at));
                shown_value.rect = rect(r.right + 2.0, r.top, LABEL, LABEL);
                all.push(shown_value);
            }
            Look::Text(text) => {
                let typed = choice.typing.as_ref().filter(|(t, _)| *t == text);
                let now = typed.map_or_else(
                    || {
                        let bytes = text_of(lists, pool, at, text);
                        clip(&crate::editor::triggers::latin(bytes))
                    },
                    |(_, t)| format!("{t}_"),
                );
                let press = Press::Type(text);
                all.push(widget(r, &now, press, (Widget::EditBox, typed.is_some())));
            }
            Look::Lines(field) => list_box(lists, (at, field, r), (choice, techs), all),
            Look::Field(field) => {
                let (caption, kind) = field.spec(0, 0);
                let text = shown(lists, at, field, techs);
                let open = choice.open.is_some_and(|(open, _)| open == field);
                if let Kind::Number(..) = kind {
                    let typed = choice.typing.as_ref().filter(|(t, _)| *t == Text::Number(field));
                    let now = typed.map_or(text, |(_, t)| format!("{t}_"));
                    let press = Press::Type(Text::Number(field));
                    all.push(widget(r, &now, press, (Widget::EditBox, typed.is_some())));
                } else {
                    opened = opened.or(open.then_some(r));
                    all.push(widget(r, &clip(&text), Press::Open(field), (Widget::ComboBox, open)));
                }
                assert!(!caption.is_empty() || kind_is_combo(kind), "a caption or a combo box");
            }
        }
    }
    assert!(at < lists.count(pool) as usize, "a record");
    Some(opened)
}

/// The list box of the lines `field` lists at `r` (the military group's two, `+0xb0` and
/// `+0xb4`, which `EESETSETCreateAIMilitaryGroup::ShowControls` 00574037 places from y 473 to
/// 563): five lines from the first shown, with scroll buttons when it has more. A press on a line
/// moves its object to the other list (00573a09, 00573f1c).
fn list_box(
    lists: &mut Lists<'_>,
    (at, field, r): (usize, Field, Rectangle),
    (choice, techs): (&Choice, &TechLists),
    all: &mut Vec<Control>,
) {
    let lines = super::combo_lines(lists, at, field, techs).unwrap_or_default();
    let mut list = ListBox::new(u32::try_from(lines.len()).unwrap_or(0), super::GROUP_ROWS);
    list.set_top(choice.group_tops[usize::from(field == Field::GroupRemove)]);
    let bar = if list.scrolls() { super::BAR } else { 0.0 };
    for row in 0..super::GROUP_ROWS {
        let Some((line, name)) = lines.get((list.top() + row) as usize) else { break };
        #[allow(clippy::cast_precision_loss, reason = "a few rows")]
        let y = r.top + row as f32 * super::LINE;
        let place = rect(r.left, y, r.right - r.left - bar, super::LINE);
        all.push(widget(place, name, Press::Choose(field, *line), (Widget::Line, false)));
    }
    if list.scrolls() {
        let half = (r.bottom - r.top) * 0.5;
        for (text, y, by) in [("^", r.top, -1), ("v", r.top + half, 1)] {
            let place = rect(r.right - bar, y, bar, half);
            all.push(widget(place, text, Press::GroupScroll(field, by), (Widget::Line, false)));
        }
    }
    assert!(matches!(field, Field::GroupAdd | Field::GroupRemove), "one of the group's lists");
    assert!(list.top() <= list.count(), "scrolled within the lines");
}

/// Whether the field's kind is drawn as a combo box.
fn kind_is_combo(kind: Kind) -> bool {
    matches!(kind, Kind::Players | Kind::Reference(_) | Kind::Names(_) | Kind::Lines(_))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::panel::Action;
    use crate::editor::triggers::empty_chunk;

    fn drawn(kind: u32, compare_players: u8) -> Vec<Control> {
        let chunk = empty_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        assert!(lists.add(Pool::Condition, b"c"), "a condition");
        lists.conditions[0].kind = kind;
        lists.conditions[0].compare_players = compare_players;
        let mut all = Vec::new();
        let techs = TechLists::default();
        let found =
            controls(&mut lists, (Pool::Condition, 0), (&Choice::default(), &techs), &mut all);
        assert!(found.is_some(), "a sub-screen laid out");
        all
    }

    fn at(c: &Control) -> (f32, f32, f32, f32) {
        (c.rect.left, c.rect.top, c.rect.right, c.rect.bottom)
    }

    fn of(all: &[Control], field: Field) -> Vec<&Control> {
        all.iter()
            .filter(|c| {
                matches!(
                    c.action,
                    Some(Action::Trigger(Press::Open(f) | Press::Field(f, _) | Press::Slide(f, _) | Press::Type(Text::Number(f)))) if f == field
                )
            })
            .collect()
    }

    /// The Player Attribute form is `ShowControls`' (00571234): the heading at (4, 448) 300 by
    /// 20, the players combo (4, 478) 150 wide, "'s" at (156, 478), the attribute combo at (168,
    /// 478), the comparison at (298, 478), the radio buttons at (353, 478) and (353, 502) and
    /// the amount's edit box at (507, 478) 59 wide.
    #[test]
    fn the_player_attribute_form_keeps_show_controls_rectangles() {
        let all = drawn(2, 0);
        let heading = all.iter().find(|c| c.text.starts_with("Player Attribute")).unwrap();
        assert_eq!(at(heading), (4.0, 448.0, 304.0, 468.0));
        assert_eq!(at(of(&all, Field::Players)[0]), (4.0, 478.0, 154.0, 497.0));
        assert_eq!(all.iter().find(|c| c.text == "'s").map(at), Some((156.0, 478.0, 166.0, 498.0)));
        assert_eq!(at(of(&all, Field::Attribute)[0]), (168.0, 478.0, 293.0, 497.0));
        assert_eq!(at(of(&all, Field::Comparison)[0]), (298.0, 478.0, 348.0, 497.0));
        let radios = of(&all, Field::ComparePlayers);
        assert_eq!(
            radios.iter().map(|c| (c.rect.left, c.rect.top)).collect::<Vec<_>>(),
            [(353.0, 478.0), (353.0, 502.0)]
        );
        assert_eq!(at(of(&all, Field::Value)[0]), (507.0, 478.0, 566.0, 497.0));
        assert!(of(&all, Field::OtherPlayers).is_empty(), "the other attribute is hidden");
        assert!(radios[0].on && !radios[1].on, "Use Amount is the one chosen");
        assert_eq!(radios[0].action, Some(Action::Trigger(Press::Field(Field::ComparePlayers, 0))));
        assert_eq!(radios[1].action, Some(Action::Trigger(Press::Field(Field::ComparePlayers, 1))));
    }

    /// With the player attribute chosen the other players' combo takes the amount's place
    /// (507, 478) and the other attribute's combo lies 5 below it (507, 502).
    #[test]
    fn the_other_players_attribute_replaces_the_amount() {
        let all = drawn(2, 1);
        assert_eq!(at(of(&all, Field::OtherPlayers)[0]), (507.0, 478.0, 657.0, 497.0));
        assert_eq!(at(of(&all, Field::OtherAttribute)[0]), (507.0, 502.0, 632.0, 521.0));
        assert!(of(&all, Field::Value).is_empty(), "the amount is hidden");
    }

    /// The Diplomacy form is `ShowControls`' (0056f8f5): the labels at (4, 476) 150 wide, (164,
    /// 476) 323 wide and "is" at (316, 498); the combo boxes at (4, 498), (164, 498) and (338,
    /// 498).
    #[test]
    fn the_diplomacy_form_keeps_show_controls_rectangles() {
        let all = drawn(5, 0);
        let label = |text: &str| all.iter().find(|c| c.text == text).map(at);
        assert_eq!(label("Player"), Some((4.0, 476.0, 154.0, 496.0)));
        assert_eq!(label("Diplomacy Towards"), Some((164.0, 476.0, 487.0, 496.0)));
        assert_eq!(label("is"), Some((316.0, 498.0, 336.0, 518.0)));
        let side = |text: &str| all.iter().find(|c| c.text == text).map(|c| c.side);
        assert_eq!(side("Player"), Some(Side::Left), "as `HideControls` leaves it");
        assert_eq!(side("Diplomacy Towards"), Some(Side::Middle));
        assert_eq!(side("is"), Some(Side::Middle));
        assert_eq!(at(of(&all, Field::Players)[0]), (4.0, 498.0, 154.0, 517.0));
        assert_eq!(at(of(&all, Field::OtherPlayers)[0]), (164.0, 498.0, 314.0, 517.0));
        assert_eq!(at(of(&all, Field::Stance)[0]), (338.0, 498.0, 488.0, 517.0));
    }

    fn text_at(all: &[Control], text: &str) -> Option<(f32, f32, f32, f32)> {
        all.iter().find(|c| c.text == text).map(at)
    }

    /// The Game form is `ShowControls`' (0056fdc1): the heading at (4, 448); three check boxes
    /// 200 wide at (14, 478), (224, 478) and (434, 478); the difficulty combo (Easy, Medium,
    /// Hard) at (14, 500); "Min" and "Max" at (264, 500) and (334, 500) 60 wide over edit boxes
    /// 59 wide at (264, 523) and (334, 523); the hour's slider of 0 to 23 at (494, 500), 99 wide,
    /// with its value 2 on from its right edge.
    #[test]
    fn the_game_form_keeps_show_controls_rectangles() {
        let all = drawn(6, 0);
        assert_eq!(text_at(&all, "Game Condition Details"), Some((4.0, 448.0, 304.0, 468.0)));
        assert_eq!(text_at(&all, "Min"), Some((264.0, 500.0, 324.0, 520.0)));
        assert_eq!(text_at(&all, "Max"), Some((334.0, 500.0, 394.0, 520.0)));
        let boxes = [
            ("Difficulty Level at", (14.0, 478.0, 214.0, 497.0)),
            ("Elapsed Time is", (224.0, 478.0, 424.0, 497.0)),
            ("Hour is at least", (434.0, 478.0, 634.0, 497.0)),
        ];
        for (caption, found) in boxes {
            let control = all.iter().find(|c| c.text == caption).unwrap();
            assert_eq!((at(control), control.widget), (found, Widget::CheckBox), "{caption}");
        }
        let difficulty = of(&all, Field::Difficulty)[0];
        assert_eq!(at(difficulty), (14.0, 500.0, 214.0, 519.0));
        assert_eq!((difficulty.widget, difficulty.text.as_str()), (Widget::ComboBox, "Medium"));
        assert_eq!(at(of(&all, Field::WindowStart)[0]), (264.0, 523.0, 323.0, 542.0));
        assert_eq!(at(of(&all, Field::WindowEnd)[0]), (334.0, 523.0, 393.0, 542.0));
        let hour = of(&all, Field::HourBound)[0];
        assert_eq!(at(hour), (494.0, 500.0, 593.0, 519.0));
        assert_eq!(hour.slider, Some(crate::editor::panel::Slider { low: 0, high: 23, at: 0 }));
        assert_eq!(
            all.iter().find(|c| c.rect.left == 595.0).map(at),
            Some((595.0, 500.0, 615.0, 520.0))
        );
    }

    /// The Player Research form (005706b5): the heading, the players' combo at (4, 478), the
    /// label "Has Researched" at (164, 478) 200 wide, and the technology combo 10 under its foot,
    /// at (164, 508), 250 wide (`PTR_00823320(0xfa)`).
    #[test]
    fn the_player_research_form_keeps_show_controls_rectangles() {
        let all = drawn(3, 0);
        assert_eq!(text_at(&all, "Player Condition Details"), Some((4.0, 448.0, 304.0, 468.0)));
        assert_eq!(text_at(&all, "Has Researched"), Some((164.0, 478.0, 364.0, 498.0)));
        assert_eq!(at(of(&all, Field::Players)[0]), (4.0, 478.0, 154.0, 497.0));
        assert_eq!(at(of(&all, Field::EpochOrTech)[0]), (164.0, 508.0, 414.0, 527.0));
    }

    /// The Trigger Attribute form (00571903): the heading at (4, 448), "The Trigger" at (14, 473)
    /// 290 wide, the trigger combo at (14, 498), and the check boxes "Is On" and "Has Fired" 100
    /// wide, at (314, 498) and 10 under its foot (314, 527).
    #[test]
    fn the_trigger_attribute_form_keeps_show_controls_rectangles() {
        let all = drawn(4, 0);
        assert_eq!(text_at(&all, "Trigger Condition Attributes"), Some((4.0, 448.0, 304.0, 468.0)));
        assert_eq!(text_at(&all, "The Trigger"), Some((14.0, 473.0, 304.0, 493.0)));
        assert_eq!(at(of(&all, Field::ConditionTrigger)[0]), (14.0, 498.0, 304.0, 517.0));
        assert_eq!(at(of(&all, Field::TestActive)[0]), (314.0, 498.0, 414.0, 517.0));
        assert_eq!(at(of(&all, Field::TestFired)[0]), (314.0, 527.0, 414.0, 546.0));
    }

    /// The Chat form (0056f729): the heading "Chat" at (4, 448) and the message's edit box at
    /// (14, 473) to (304, 493); the form has no player combo box.
    #[test]
    fn the_chat_form_keeps_show_controls_rectangles() {
        let all = drawn(7, 0);
        assert_eq!(text_at(&all, "Chat"), Some((4.0, 448.0, 304.0, 468.0)));
        let edit = all.iter().find(|c| c.widget == Widget::EditBox).unwrap();
        assert_eq!(at(edit), (14.0, 473.0, 304.0, 493.0));
        assert_eq!(edit.action, Some(Action::Trigger(Press::Type(Text::Chat))));
        assert!(of(&all, Field::Players).is_empty(), "no players combo");
    }

    /// The hour slider moves the record and the difficulty steps through its three names.
    #[test]
    fn the_game_form_writes_through_its_controls() {
        let chunk = empty_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        assert!(lists.add(Pool::Condition, b"c"), "a condition");
        lists.conditions[0].kind = 6;
        let techs = TechLists::default();
        assert!(super::super::step_field(&mut lists, 0, Field::HourBound, 7, &techs));
        assert_eq!(lists.conditions[0].hour_bound, 7);
        let thumb = slide(&mut lists, 0, Field::HourBound, (&techs, &Choice::default()));
        assert_eq!(thumb.map(|t| t.at), Some(7));
        assert!(super::super::step_field(&mut lists, 0, Field::Difficulty, 1, &techs));
        assert_eq!(lists.conditions[0].difficulty, 2);
        assert!(super::super::step_field(&mut lists, 0, Field::Difficulty, 1, &techs));
        assert_eq!(lists.conditions[0].difficulty, 0, "Hard wraps to Easy");
    }

    fn drawn_effect(category: u32, kind: u32) -> Vec<Control> {
        let chunk = empty_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        assert!(lists.add(Pool::Effect, b"e"), "an effect");
        lists.effects[0].words.category = category;
        lists.effects[0].words.player_kind = kind;
        let mut all = Vec::new();
        let techs = TechLists::default();
        let found = controls(&mut lists, (Pool::Effect, 0), (&Choice::default(), &techs), &mut all);
        assert!(found.is_some(), "a form laid out");
        all
    }

    /// The Player effect (0057a231): the heading at (4, 448) 210 wide, "Action" at (10, 473) 200
    /// wide over the action's combo at (10, 498) 200 wide, "Player" at (220, 473) 175 wide over
    /// the players' combo at (220, 498) 175 wide (the page makes it with `0xaf`).
    #[test]
    fn the_player_effect_form_keeps_show_controls_rectangles() {
        let all = drawn_effect(2, 0);
        assert_eq!(text_at(&all, "Player Effect"), Some((4.0, 448.0, 214.0, 468.0)));
        assert_eq!(text_at(&all, "Action"), Some((10.0, 473.0, 210.0, 493.0)));
        assert_eq!(text_at(&all, "Player"), Some((220.0, 473.0, 395.0, 493.0)));
        assert_eq!(at(of(&all, Field::EffectKind)[0]), (10.0, 498.0, 210.0, 517.0));
        assert_eq!(at(of(&all, Field::EffectPlayers)[0]), (220.0, 498.0, 395.0, 517.0));
        assert!(of(&all, Field::EffectOtherPlayers).is_empty(), "Victory adds nothing");
    }

    /// Diplomacy (0057aa4f): "To" 20 square at (405, 498), "Player" at (435, 473) over the other
    /// players' combo at (435, 498), 175 wide, and "Diplomacy" at (435, 522) 100 wide over the
    /// stance's combo, 100 wide (`ChangeWidth(100)`), 3 under its foot at (435, 545).
    #[test]
    fn the_diplomacy_effect_form_keeps_show_controls_rectangles() {
        let all = drawn_effect(2, 3);
        assert_eq!(text_at(&all, "To"), Some((405.0, 498.0, 425.0, 518.0)));
        assert_eq!(text_at(&all, "Diplomacy"), Some((435.0, 522.0, 535.0, 542.0)));
        assert_eq!(at(of(&all, Field::EffectOtherPlayers)[0]), (435.0, 498.0, 610.0, 517.0));
        assert_eq!(at(of(&all, Field::EffectStance)[0]), (435.0, 545.0, 535.0, 564.0));
        assert_eq!(at(of(&all, Field::EffectPlayers)[0]), (220.0, 498.0, 395.0, 517.0));
    }

    /// Award Civ Points (0057a82f): "Amount" at (405, 473) to (480, 493) over the edit box at
    /// (405, 493), 59 wide.
    #[test]
    fn the_civ_points_effect_form_keeps_show_controls_rectangles() {
        let all = drawn_effect(2, 6);
        assert_eq!(text_at(&all, "Amount"), Some((405.0, 473.0, 480.0, 493.0)));
        let edit = of(&all, Field::CivilizationPoints)[0];
        assert_eq!((at(edit), edit.widget), ((405.0, 493.0, 464.0, 512.0), Widget::EditBox));
    }

    /// Set-Attribute Level (0057adde): "Attribute" at (405, 473) to (480, 493); the attribute's
    /// combo 5 on at (485, 473), 125 wide; the operation's 3 under the label's foot at (485,
    /// 496), 165 wide; "Amount" 5 under that at (485, 520), 75 wide; and the edit box, 59 wide
    /// (`UIControl::GetWidth`), ending at the operation's right edge, 650: at (591, 520).
    #[test]
    fn the_resource_effect_form_keeps_show_controls_rectangles() {
        let all = drawn_effect(2, 4);
        assert_eq!(text_at(&all, "Attribute"), Some((405.0, 473.0, 480.0, 493.0)));
        assert_eq!(text_at(&all, "Amount"), Some((485.0, 520.0, 560.0, 540.0)));
        assert_eq!(at(of(&all, Field::Resource)[0]), (485.0, 473.0, 610.0, 492.0));
        assert_eq!(at(of(&all, Field::ResourceOperation)[0]), (485.0, 496.0, 650.0, 515.0));
        let edit = of(&all, Field::ResourceAmount)[0];
        assert_eq!((at(edit), edit.widget), ((591.0, 520.0, 650.0, 539.0), Widget::EditBox));
        assert_eq!(edit.rect.right, of(&all, Field::ResourceOperation)[0].rect.right);
    }

    /// The Trigger effect (0057e942): the heading at (4, 448), "Trigger" at (10, 473) over the
    /// trigger's combo at (10, 498), "State" 10 right at (220, 473) over the state's combo at
    /// (220, 498), each 200 wide; a press steps the state through On, Off, Fired and Not Fired.
    #[test]
    fn the_trigger_effect_form_keeps_show_controls_rectangles() {
        let all = drawn_effect(3, 0);
        assert_eq!(text_at(&all, "Trigger Effect"), Some((4.0, 448.0, 214.0, 468.0)));
        assert_eq!(text_at(&all, "Trigger"), Some((10.0, 473.0, 210.0, 493.0)));
        assert_eq!(text_at(&all, "State"), Some((220.0, 473.0, 420.0, 493.0)));
        assert_eq!(at(of(&all, Field::EffectTrigger)[0]), (10.0, 498.0, 210.0, 517.0));
        let state = of(&all, Field::EffectKind)[0];
        assert_eq!((at(state), state.text.as_str()), ((220.0, 498.0, 420.0, 517.0), "On"));
        assert!(of(&all, Field::EffectPlayers).is_empty(), "no players combo");
    }

    /// The Class-Attribute effect's combo shows the stored attribute less 0x14
    /// (`EESETSETSetObjectClassAttribute::WriteControls` 0057dc0e) and stores the line plus
    /// 0x14, as the game's attributes 20 to 41 (`game::attributes::PORTED_CLASS`) are.
    #[test]
    fn the_class_attribute_combo_stores_the_games_numbers() {
        let chunk = empty_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        assert!(lists.add(Pool::Effect, b"e"), "an effect");
        lists.effects[0].words.category = 1;
        lists.effects[0].words.object_kind = 12;
        let techs = TechLists::default();
        assert!(super::super::step_field(&mut lists, 0, Field::EffectAttribute, 3, &techs));
        assert_eq!(lists.effects[0].words.attribute, 23, "line 3 is attribute 20 + 3");
        assert_eq!(super::super::value(&mut lists, 0, Field::EffectAttribute), Some(3));
        lists.effects[0].words.object_kind = 8;
        lists.effects[0].words.attribute = 5;
        assert!(super::super::step_field(&mut lists, 0, Field::EffectAttribute, 1, &techs));
        assert_eq!(lists.effects[0].words.attribute, 6, "a unit attribute is stored as it is");
    }

    /// An effect of no category has no form.
    #[test]
    fn an_effect_of_no_category_has_no_form() {
        let chunk = empty_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        assert!(lists.add(Pool::Effect, b"e"), "an effect");
        lists.effects[0].words.category = 0;
        let mut all = Vec::new();
        let techs = TechLists::default();
        let found = controls(&mut lists, (Pool::Effect, 0), (&Choice::default(), &techs), &mut all);
        assert!(found.is_none() && all.is_empty(), "nothing drawn");
    }

    /// A type without a sub-screen laid out here keeps the form's columns.
    #[test]
    fn other_types_are_left_to_the_columns() {
        let chunk = empty_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        assert!(lists.add(Pool::Condition, b"c"), "a condition");
        let mut all = Vec::new();
        let techs = TechLists::default();
        lists.conditions[0].kind = 1;
        let found =
            controls(&mut lists, (Pool::Condition, 0), (&Choice::default(), &techs), &mut all);
        assert!(found.is_none() && all.is_empty(), "nothing drawn");
    }
}
