//! The effect sub-screens' controls at the rectangles of their `ShowControls`, beyond the Player
//! and Trigger effects' (`sub_screens`).
//!
//! **The original [sure for the positions, read from each function; floats from
//! `Empire Earth.exe`, strings from `Language.dll`; the sizes from `FUN_00571b93`, which makes
//! the page's shared controls once].** Labels are 149 by 19 until a form gives its own
//! rectangle, number boxes 59 wide, radio buttons 124, sliders 99, the message's box 249 by 79
//! (the dialogue's 224), one line 19. A category's form draws its heading at (4, 448), "Action"
//! at (10, 473) over the action's combo box at (10, 498), 200 wide, and the players' or the
//! object's beside it at (220, 473); the action's own form adds the rest:
//!
//! - **Object** (`EESETSETObject` 00578e13): To Object 00579ad5, To Area 00579640, Stance
//!   0057e371, Attribute 0057d97f, Owner 0057e117, Name 0057df69, Face 005760f0 (its class is
//!   called `LogObject`) and Class Attribute 0057dcbe; Create, Freeze, Unfreeze, Kill and
//!   Remove add nothing.
//! - **Player** (`EESETSETPlayer` 0057a231): the camera 0057bce0, the technology 0057b30c and
//!   the flare 00577fe2.
//! - **Media** (`EESETSETMedia` 00576664): the sound 00576e9e, the text 00576abf, the dialogue
//!   00577233 and the message 005779eb.
//! - **Game** (`EESETSETGame` 00574963): the hour 0057554c, the cycle 005753a6, the calamity
//!   0057503c, the graphic effect 00575aa8 and the weather 00574c8a; the cinematic's 00575e77
//!   is `type_page::sliders`.
//! - **AI** (`EESETSETAI` 005734e3): the target 005784f4, the group 00574037, the toggle
//!   0057e5d6, the favourites 0040fa80 and, for Build Object and Maintain Object, 00576302 (slot
//!   5 of their tables 0082e49c and 0082e47c); the variable's 0057cd55 is `type_page::sliders`.
//!
//! **The port's [port].** A pair of radio buttons is one field, and the combo box under a Use
//! Area pair lists what the pair chooses, its label saying which (`FUN_00577c21`). The military
//! group's two list boxes are combo boxes at the list boxes' left and top.

use super::sub_screens::{Look, Put, Say, put, say};
use super::{Field, Text, effect_kind};
use crate::editor::panel::Side;
use crate::editor::triggers::Lists;

type Parts = (Vec<Say>, Vec<Put>);

/// A combo box or a number box over `field`.
fn field(field: Field, at: (f32, f32), width: f32) -> Put {
    put(Look::Field(field), at, width)
}

/// A one line edit box over an effect's text.
fn text(text: Text, at: (f32, f32), width: f32) -> Put {
    put(Look::Text(text), at, width)
}

/// A pair of radio buttons over `field`, the second 1 under the first's foot.
fn pair(field: Field, at: (f32, f32), (on, off): (&'static str, &'static str)) -> [Put; 2] {
    let one = |at, caption, when| put(Look::Pick(field, caption, when), at, 124.0);
    [one(at, on, true), one((at.0, at.1 + 20.0), off, false)]
}

/// The label over the combo box of a Use Area pair.
fn place(area: bool, at: (f32, f32), width: f32) -> Say {
    say(if area { "Area" } else { "Object" }, at, width)
}

/// The heading, "Action" and the action's combo box.
fn head(title: &str) -> Parts {
    let says = vec![say(title, (4.0, 448.0), 206.0), say("Action", (10.0, 473.0), 200.0)];
    (says, vec![field(Field::EffectKind, (10.0, 498.0), 200.0)])
}

/// The labels and controls of effect `at`, or none when its form is not here.
pub(super) fn parts(lists: &Lists<'_>, at: usize) -> Option<Parts> {
    let effect = lists.effects.get(at)?;
    let kind = effect_kind(lists, at);
    let flags = &effect.flags;
    let parts = match effect.words.category {
        1 => object(kind),
        2 if kind == 1 => camera(flags.flare_at_object != 0, flags.flag_189 != 0),
        2 => player(kind, flags.flare_at_object != 0)?,
        4 => media(kind, flags.clear_text != 0),
        5 => game(kind, flags.game_at_area != 0),
        6 => ai(kind, flags.flag_189 != 0),
        _ => return None,
    };
    assert!(!parts.0.is_empty(), "a heading");
    assert!(!parts.1.is_empty(), "controls");
    Some(parts)
}

/// The Object effect's forms.
fn object(kind: u32) -> Parts {
    use Field as F;
    let (mut says, mut puts) = head("Object Effect");
    says[0] = say("Object Effect", (4.0, 448.0), 300.0);
    says.push(say("Object", (220.0, 473.0), 200.0));
    puts.push(field(F::EffectObject, (220.0, 498.0), 200.0));
    match kind {
        5 | 6 => {
            let (caption, to) =
                if kind == 5 { ("Object", F::TargetObject) } else { ("Area", F::SecondObject) };
            says.push(say("To", (425.0, 473.0), 25.0).centred());
            says.push(say(caption, (455.0, 448.0), 200.0));
            says.push(say("Action", (455.0, 502.0), 200.0));
            puts.push(field(to, (455.0, 473.0), 200.0));
            puts.push(field(F::Order, (455.0, 527.0), 200.0));
        }
        7 | 9 => {
            let (caption, to, width) = if kind == 7 {
                ("Stance", F::Behaviour, 200.0)
            } else {
                ("Owner", F::OwnerPlayers, 175.0)
            };
            says.push(say("To", (425.0, 473.0), 25.0).centred());
            says.push(say(caption, (455.0, 473.0), width));
            puts.push(field(to, (455.0, 498.0), width));
        }
        8 | 12 => {
            says.push(say("Attribute", (430.0, 448.0), 200.0));
            puts.push(field(F::EffectAttribute, (430.0, 473.0), 200.0));
            puts.push(field(F::AttributeOperation, (430.0, 502.0), 100.0));
            puts.push(field(F::AttributeValue, (535.0, 502.0), 59.0));
            puts.push(put(Look::Check(F::UsePercent, "Use Percent"), (430.0, 526.0), 100.0));
        }
        10 => {
            says.push(say("Name", (430.0, 473.0), 150.0));
            puts.push(text(Text::ObjectName, (430.0, 498.0), 150.0));
        }
        11 => {
            says.push(say("Degrees", (425.0, 473.0), 100.0));
            says.push(say("Snap", (534.0, 473.0), 100.0));
            puts.push(field(F::AttributeValue, (425.0, 498.0), 59.0));
            puts.push(put(Look::Check(F::UsePercent, ""), (534.0, 498.0), 20.0));
        }
        _ => {}
    }
    assert!(says.len() >= 3, "the object named");
    assert!(puts.len() >= 2, "and chosen");
    (says, puts)
}

/// The Player effect's technology and flare, and the actions that add nothing.
fn player(kind: u32, at_area: bool) -> Option<Parts> {
    use Field as F;
    let (mut says, mut puts) = head("Player Effect");
    says.push(say("Player", (220.0, 473.0), 175.0));
    puts.push(field(F::EffectPlayers, (220.0, 498.0), 175.0));
    match kind {
        5 => {
            puts.extend(pair(F::TechAdd, (405.0, 448.0), ("Add", "Remove")));
            says.push(say("Technology", (405.0, 498.0), 254.0));
            puts.push(field(F::Tech, (405.0, 521.0), 254.0));
        }
        7..=10 => {}
        11 => {
            puts.extend(pair(F::PlaceAtArea, (430.0, 473.0), ("Use Area", "Use Object")));
            says.push(place(at_area, (564.0, 473.0), 175.0));
            let to = if at_area { F::EffectArea } else { F::PlaceObject };
            puts.push(field(to, (564.0, 492.0), 175.0));
        }
        _ => return None,
    }
    assert!(says.len() >= 3 && puts.len() >= 2, "the players named and chosen");
    assert!(kind <= 11, "one of the twelve actions");
    Some((says, puts))
}

/// The camera's form: the players under the action, where it moves, what it faces, and its
/// speed and zoom.
fn camera(at_area: bool, faces_area: bool) -> Parts {
    use Field as F;
    let (mut says, mut puts) = head("Player Effect");
    says.extend([
        say("Player", (10.0, 522.0), 175.0),
        say("Move Camera", (220.0, 448.0), 175.0),
        place(at_area, (220.0, 515.0), 175.0),
        say("Face Camera", (400.0, 448.0), 175.0),
        place(faces_area, (400.0, 515.0), 175.0),
        say("Scroll Speed", (580.0, 473.0), 140.0),
        say("Zoom Level", (580.0, 515.0), 140.0),
    ]);
    puts.push(field(F::EffectPlayers, (10.0, 545.0), 175.0));
    let words = ("Use Area", "Use Object");
    puts.extend(pair(F::PlaceAtArea, (220.0, 473.0), words));
    let to = if at_area { F::EffectArea } else { F::PlaceObject };
    puts.push(field(to, (220.0, 534.0), 175.0));
    puts.extend(pair(F::LookAtArea, (400.0, 473.0), words));
    let faced = if faces_area { F::LookArea } else { F::LookObject };
    puts.push(field(faced, (400.0, 534.0), 175.0));
    puts.push(put(Look::Check(F::FirstBox, "Follow"), (580.0, 448.0), 100.0));
    puts.push(put(Look::Check(F::SecondBox, "Track"), (690.0, 448.0), 100.0));
    for (slid, top) in [(F::ScrollSpeed, 473.0), (F::Zoom, 515.0)] {
        puts.push(put(Look::Shown(slid, Side::Left), (721.0, top), 70.0));
        puts.push(Put { height: 20.0, ..put(Look::Track(slid), (580.0, top + 21.0), 210.0) });
    }
    assert_eq!(says.len(), 9, "the form's labels");
    assert_eq!(puts.len(), 14, "and controls");
    (says, puts)
}

/// A sound's label: "File Name" (0x76a5) and, after it, what the name must end in (0x76a6). The
/// other ending, "Use Object" (0x76a7), shows only when the form's byte `+4` is clear, and the
/// one place that makes the form sets it (0057641e).
const FILE_NAME: &str = "File Name(include \".mp3\" or \".wav\" extension)";

/// The Media effect's forms.
fn media(kind: u32, clears: bool) -> Parts {
    use Field as F;
    let (mut says, mut puts) = head("Media Effect");
    match kind {
        0 => {
            says.push(say(FILE_NAME, (220.0, 473.0), 250.0));
            puts.push(text(Text::Sound, (220.0, 498.0), 250.0));
        }
        1 => {
            says.push(say("Text Object", (220.0, 473.0), 150.0));
            puts.push(field(F::TextSlot, (220.0, 498.0), 150.0));
            puts.extend(pair(F::ClearText, (380.0, 473.0), ("Clear", "Add Line")));
            if !clears {
                says.push(say("Description", (220.0, 522.0), 150.0));
                puts.push(text(Text::Replacement, (380.0, 522.0), 250.0));
            }
        }
        _ => {
            says.push(say("Player", (220.0, 448.0), 175.0));
            says.push(say("Message", (405.0, 448.0), 225.0));
            puts.push(field(F::MediaPlayers, (220.0, 471.0), 175.0));
            let wide = if kind == 2 { 224.0 } else { 249.0 };
            puts.push(Put { height: 79.0, ..text(Text::Message, (405.0, 471.0), wide) });
            if kind == 2 {
                says.push(say(FILE_NAME, (220.0, 522.0), 175.0));
                says.push(say("Camera Scroll Speed", (635.0, 448.0), 160.0));
                says.push(say("Duration In Seconds", (635.0, 494.0), 160.0));
                says.push(say("Object", (10.0, 522.0), 200.0));
                puts.push(text(Text::Sound, (220.0, 544.0), 175.0));
                let track = put(Look::Track(F::ScrollSpeed), (635.0, 469.0), 110.0);
                puts.push(Put { height: 20.0, ..track });
                puts.push(put(Look::Shown(F::ScrollSpeed, Side::Right), (746.0, 469.0), 49.0));
                puts.push(field(F::Duration, (635.0, 515.0), 59.0));
                puts.push(field(F::EffectObject, (10.0, 544.0), 200.0));
            } else {
                says.push(say("Duration In Seconds", (220.0, 495.0), 175.0));
                puts.push(field(F::Duration, (220.0, 518.0), 59.0));
            }
        }
    }
    assert!(says.len() >= 3, "the form's labels");
    assert!(puts.len() >= 2, "and controls");
    (says, puts)
}

/// The Game effect's forms.
fn game(kind: u32, at_area: bool) -> Parts {
    use Field as F;
    let (mut says, mut puts) = head("Game Effect");
    match kind {
        0 => {
            says.push(say("24 Hour Time", (220.0, 473.0), 100.0).centred());
            puts.push(put(Look::Track(F::GameValue), (220.0, 498.0), 99.0));
            puts.push(put(Look::Shown(F::GameValue, Side::Middle), (260.0, 522.0), 20.0));
        }
        1 => {
            says.push(say("Day Night Cycle Time", (220.0, 473.0), 200.0).centred());
            says.push(say("seconds", (330.0, 496.0), 90.0));
            puts.push(field(F::GameValue2, (270.0, 496.0), 59.0));
        }
        2 | 3 => {
            let caption = if kind == 2 { "Calamity" } else { "Graphic Effect" };
            says.push(say(caption, (220.0, 473.0), 200.0));
            puts.push(field(F::Calamity, (220.0, 498.0), 200.0));
            puts.extend(pair(F::GameAtArea, (430.0, 448.0), ("Use Area", "Use Object")));
            says.push(place(at_area, (430.0, 498.0), 200.0));
            let to = if at_area { F::GameArea } else { F::GameObject };
            puts.push(field(to, (430.0, 521.0), 200.0));
        }
        6 => {
            let look = Look::Check(F::Weather, "Active Ambient Weather");
            puts.push(put(look, (220.0, 498.0), 200.0));
        }
        _ => {}
    }
    assert!(says.len() >= 2, "the form's labels");
    assert!(!puts.is_empty(), "and controls");
    (says, puts)
}

/// The AI effect's forms.
fn ai(kind: u32, at_area: bool) -> Parts {
    use Field as F;
    let (mut says, mut puts) = head("AI Effect");
    says.push(say("Player", (220.0, 473.0), 175.0));
    puts.push(field(F::EffectPlayers, (220.0, 498.0), 175.0));
    let words = ("Use Area", "Use Object");
    let to = if at_area { F::LookArea } else { F::LookObject };
    match kind {
        0 => {
            puts.extend(pair(F::AiAdd, (405.0, 473.0), ("Add", "Remove")));
            puts.extend(pair(F::FirstBox, (534.0, 473.0), ("Attack", "Defend")));
            puts.extend(pair(F::LookAtArea, (270.0, 522.0), words));
            says.push(place(at_area, (405.0, 522.0), 175.0));
            puts.push(field(to, (405.0, 545.0), 175.0));
        }
        1 => {
            puts.push(put(Look::Check(F::FirstBox, "Attack"), (4.0, 524.0), 85.0));
            puts.push(put(Look::Check(F::SecondBox, "Favorites"), (4.0, 544.0), 85.0));
            puts.extend(pair(F::LookAtArea, (94.0, 524.0), words));
            says.push(place(at_area, (223.0, 524.0), 175.0));
            puts.push(field(to, (223.0, 547.0), 175.0));
            says.push(say("Objects To Add", (405.0, 448.0), 195.0));
            says.push(say("ObjectsAdded", (601.0, 448.0), 195.0).righted());
            for (list, left) in [(F::GroupAdd, 405.0), (F::GroupRemove, 601.0)] {
                puts.push(Put { height: 90.0, ..put(Look::Lines(list), (left, 473.0), 195.0) });
            }
        }
        2 | 3 => {
            says.push(say("Object", (405.0, 473.0), 200.0));
            puts.push(field(F::LookObject, (405.0, 496.0), 200.0));
        }
        4 => {
            says.push(say("AI Toggle", (405.0, 473.0), 200.0));
            puts.push(field(F::AiToggle, (405.0, 496.0), 200.0));
            puts.extend(pair(F::AiOn, (405.0, 524.0), ("On", "Off")));
        }
        6 => {
            let units = [
                (F::FavoriteAir, "Favorite Air", 10.0),
                (F::FavoriteLand, "Favorite Land", 220.0),
                (F::FavoriteSea, "Favorite Sea", 430.0),
            ];
            for (unit, caption, left) in units {
                says.push(say(caption, (left, 522.0), 200.0));
                puts.push(field(unit, (left, 545.0), 200.0));
            }
        }
        _ => {}
    }
    assert!(says.len() >= 3, "the players named");
    assert!(puts.len() >= 2, "and chosen");
    (says, puts)
}

#[cfg(test)]
mod tests {
    use super::super::{Choice, Pool, Press, TechLists, sub_screens};
    use super::*;
    use crate::editor::panel::{Action, Control, DESIGN, Widget};
    use crate::editor::triggers::empty_chunk;

    /// The controls of an effect of `category` and action `kind`, its flags as `set` leaves
    /// them.
    fn drawn(
        (category, kind): (u32, u32),
        set: impl Fn(&mut scenario::triggers::Effect<'_>),
    ) -> Vec<Control> {
        let chunk = empty_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        assert!(lists.add(Pool::Effect, b"e"), "an effect");
        let effect = &mut lists.effects[0];
        effect.words.category = category;
        match category {
            1 => effect.words.object_kind = kind,
            2 => effect.words.player_kind = kind,
            4 => effect.words.media_kind = kind,
            5 => effect.words.game_kind = kind,
            _ => effect.ai_kind = kind,
        }
        set(effect);
        let (mut all, techs) = (Vec::new(), TechLists::default());
        let picked = (Pool::Effect, 0);
        let found =
            sub_screens::controls(&mut lists, picked, (&Choice::default(), &techs), &mut all);
        assert!(found.is_some(), "a form for {category}, {kind}");
        all
    }

    fn place_of(c: &Control) -> (f32, f32, f32) {
        (c.rect.left, c.rect.top, c.rect.right)
    }

    fn named(all: &[Control], text: &str) -> Vec<(f32, f32, f32)> {
        all.iter().filter(|c| c.text == text).map(place_of).collect()
    }

    fn of(all: &[Control], field: Field) -> Vec<(f32, f32, f32)> {
        let on = |c: &&Control| match c.action {
            Some(Action::Trigger(
                Press::Open(f)
                | Press::Field(f, _)
                | Press::Slide(f, _)
                | Press::Type(Text::Number(f)),
            )) => f == field,
            _ => false,
        };
        all.iter().filter(on).map(place_of).collect()
    }

    /// Every effect has a form of its own; its controls are on the design, and no two that take
    /// a press overlap.
    #[test]
    fn every_form_is_on_the_design_and_clear_of_itself() {
        for (category, kinds) in [(1, 13), (2, 12), (4, 4), (5, 7), (6, 7)] {
            for kind in 0..kinds {
                let all = drawn((category, kind), |_| {});
                let pressed: Vec<&Control> = all.iter().filter(|c| c.action.is_some()).collect();
                for (at, c) in pressed.iter().enumerate() {
                    let r = c.rect;
                    assert!(r.left >= 0.0 && r.right <= DESIGN.0 && r.bottom <= 567.0, "{kind}");
                    for other in &pressed[at + 1..] {
                        let o = other.rect;
                        let apart = r.right <= o.left
                            || o.right <= r.left
                            || r.bottom <= o.top
                            || o.bottom <= r.top;
                        assert!(apart, "{category}, {kind}: {} over {}", c.text, other.text);
                    }
                }
            }
        }
    }

    /// The Object effect's forms (00578e13 and its eight).
    #[test]
    fn the_object_forms_keep_show_controls_rectangles() {
        let all = drawn((1, 5), |_| {});
        assert_eq!(named(&all, "Object Effect"), [(4.0, 448.0, 304.0)]);
        assert_eq!(of(&all, Field::EffectObject), [(220.0, 498.0, 420.0)]);
        assert_eq!(named(&all, "To"), [(425.0, 473.0, 450.0)]);
        assert_eq!(of(&all, Field::TargetObject), [(455.0, 473.0, 655.0)]);
        assert_eq!(of(&all, Field::Order), [(455.0, 527.0, 655.0)]);
        assert_eq!(of(&drawn((1, 6), |_| {}), Field::SecondObject), [(455.0, 473.0, 655.0)]);
        assert_eq!(of(&drawn((1, 7), |_| {}), Field::Behaviour), [(455.0, 498.0, 655.0)]);
        assert_eq!(of(&drawn((1, 9), |_| {}), Field::OwnerPlayers), [(455.0, 498.0, 630.0)]);
        for kind in [8, 12] {
            let all = drawn((1, kind), |_| {});
            assert_eq!(of(&all, Field::EffectAttribute), [(430.0, 473.0, 630.0)]);
            assert_eq!(of(&all, Field::AttributeOperation), [(430.0, 502.0, 530.0)]);
            assert_eq!(of(&all, Field::AttributeValue), [(535.0, 502.0, 594.0)]);
            assert_eq!(of(&all, Field::UsePercent), [(430.0, 526.0, 530.0)]);
        }
        let all = drawn((1, 10), |e| e.texts.object_name = b"Wellington");
        assert_eq!(named(&all, "Wellington"), [(430.0, 498.0, 580.0)]);
        let all = drawn((1, 11), |_| {});
        assert_eq!(named(&all, "Degrees"), [(425.0, 473.0, 525.0)]);
        assert_eq!(of(&all, Field::UsePercent), [(534.0, 498.0, 554.0)]);
    }

    /// A pair of radio buttons is one field: the one chosen presses nothing, the other turns
    /// the byte, and the combo box lists what is chosen (00577fe2, 0057503c, 0057bce0).
    #[test]
    fn the_place_pairs_choose_the_combo_box() {
        for (chosen, wanted, hidden) in
            [(1, Field::EffectArea, Field::PlaceObject), (0, Field::PlaceObject, Field::EffectArea)]
        {
            let all = drawn((2, 11), |e| e.flags.flare_at_object = chosen);
            let pair = of(&all, Field::PlaceAtArea);
            assert_eq!(pair, [(430.0, 473.0, 554.0), (430.0, 493.0, 554.0)]);
            let on: Vec<bool> =
                all.iter().filter(|c| c.widget == Widget::RadioButton).map(|c| c.on).collect();
            assert_eq!(on, [chosen == 1, chosen == 0], "Use Area, then Use Object");
            assert_eq!(of(&all, wanted), [(564.0, 492.0, 739.0)]);
            assert!(of(&all, hidden).is_empty(), "one combo box");
        }
        let all = drawn((5, 2), |e| e.flags.game_at_area = 1);
        assert_eq!(of(&all, Field::GameAtArea), [(430.0, 448.0, 554.0), (430.0, 468.0, 554.0)]);
        assert_eq!(of(&all, Field::GameArea), [(430.0, 521.0, 630.0)]);
        let all = drawn((2, 1), |_| {});
        assert_eq!(of(&all, Field::EffectPlayers), [(10.0, 545.0, 185.0)]);
        assert_eq!(of(&all, Field::ScrollSpeed), [(580.0, 494.0, 790.0)]);
        assert_eq!(of(&all, Field::Zoom), [(580.0, 536.0, 790.0)]);
        assert_eq!(of(&all, Field::SecondBox), [(690.0, 448.0, 790.0)]);
        assert_eq!(named(&all, "Snap"), [(721.0, 473.0, 791.0)], "a speed of 0");
        assert_eq!(named(&all, "Current"), [(721.0, 515.0, 791.0)], "a zoom of 0");
        let all = drawn((2, 1), |e| (e.field_114, e.field_118) = (100, 52));
        assert_eq!((named(&all, "Slow").len(), named(&all, "Close In").len()), (1, 1));
        let all = drawn((2, 1), |e| (e.field_114, e.field_118) = (40, 81));
        assert_eq!((named(&all, "40").len(), named(&all, "30").len()), (1, 1), "less 51");
    }

    /// The Media forms (00576664 and its four).
    #[test]
    fn the_media_forms_keep_show_controls_rectangles() {
        let all = drawn((4, 0), |e| e.texts.sound = b"horn.wav");
        assert_eq!(named(&all, "horn.wav"), [(220.0, 498.0, 470.0)]);
        assert_eq!(named(&all, FILE_NAME), [(220.0, 473.0, 470.0)]);
        let all = drawn((4, 1), |e| {
            (e.flags.clear_text, e.texts.replacement) = (0, b"Hold the farm");
        });
        assert_eq!(named(&all, "Hold the farm"), [(380.0, 522.0, 630.0)]);
        assert!(named(&drawn((4, 1), |e| e.flags.clear_text = 1), "Description").is_empty());
        let all = drawn((4, 2), |e| e.texts.message = b"Sire");
        let message = all.iter().find(|c| c.text == "Sire").unwrap();
        assert_eq!((message.rect.top, message.rect.bottom), (471.0, 550.0));
        assert_eq!(of(&all, Field::EffectObject), [(10.0, 544.0, 210.0)]);
        assert_eq!(of(&all, Field::Duration), [(635.0, 515.0, 694.0)]);
        assert_eq!(of(&all, Field::ScrollSpeed), [(635.0, 469.0, 745.0)]);
        assert_eq!(of(&drawn((4, 3), |_| {}), Field::Duration), [(220.0, 518.0, 279.0)]);
    }

    /// The Game and AI forms (00574963 and 005734e3 and theirs), and the hour's slider of 0 to
    /// 23.
    #[test]
    fn the_game_and_ai_forms_keep_show_controls_rectangles() {
        let all = drawn((5, 0), |e| e.words.game_value = 14);
        assert_eq!(of(&all, Field::GameValue), [(220.0, 498.0, 319.0)]);
        let thumb = all.iter().find_map(|c| c.slider).unwrap();
        assert_eq!((thumb.low, thumb.high, thumb.at), (0, 23, 14));
        assert_eq!(named(&all, "14"), [(260.0, 522.0, 280.0)], "the hour under it");
        assert_eq!(of(&drawn((5, 1), |_| {}), Field::GameValue2), [(270.0, 496.0, 329.0)]);
        assert_eq!(of(&drawn((5, 6), |_| {}), Field::Weather), [(220.0, 498.0, 420.0)]);
        let all = drawn((6, 0), |_| {});
        assert_eq!(of(&all, Field::AiAdd), [(405.0, 473.0, 529.0), (405.0, 493.0, 529.0)]);
        assert_eq!(of(&all, Field::FirstBox), [(534.0, 473.0, 658.0), (534.0, 493.0, 658.0)]);
        assert_eq!(of(&all, Field::LookObject), [(405.0, 545.0, 580.0)]);
        assert_eq!(of(&drawn((6, 3), |_| {}), Field::LookObject), [(405.0, 496.0, 605.0)]);
        let all = drawn((6, 4), |_| {});
        assert_eq!(of(&all, Field::AiToggle), [(405.0, 496.0, 605.0)]);
        assert_eq!(of(&all, Field::AiOn), [(405.0, 524.0, 529.0), (405.0, 544.0, 529.0)]);
        let all = drawn((6, 6), |_| {});
        assert_eq!(of(&all, Field::FavoriteLand), [(220.0, 545.0, 420.0)]);
    }
}
