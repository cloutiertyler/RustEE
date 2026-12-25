//! The effect page's fields for each kind of effect, as the kinds' `ReadControls` read them
//! (`EESETSEffectType`'s slot 2) and `WriteControls` show them (slot 4).
//!
//! Where an effect takes an area or an object, its Use Area and Use Object radios keep one byte
//! (`+0x18f` for the camera's and the flare's place, 0057b74b and 00577d90; `+0x189` for what
//! the camera faces and for the AI's target, 0057b74b, 00578265 and 00573b24; `+0x192` for a
//! calamity or a graphic, 00575765), and one combo box lists areas or objects by it and writes
//! the area's word or the object's. The port shows the radios as one box, Use Area.
//!
//! The military group (`EESETSETCreateAIMilitaryGroup`) keeps the objects whose units it takes
//! in the effect's list at `+0x8`: each object of the scenario stands in one of two list boxes,
//! and pressing a line moves it to the other, the effect's kept in the objects' order
//! (`AddObject` 00573a09, `RemoveObject` 00573f1c). The port's two boxes are combo boxes.

use super::{Field, Kind, TechLists, Text, ai_ranges, clip, combos, effect_kind, word};
use crate::editor::triggers::{Lists, Pool};

/// The fields of an attribute effect, a unit's or a class's (0057d81e).
const ATTRIBUTE_FIELDS: [Field; 5] = [
    Field::EffectObject,
    Field::EffectAttribute,
    Field::AttributeOperation,
    Field::AttributeValue,
    Field::UsePercent,
];

/// The camera's fields (0057b74b), by [`camera`]: where it goes to and what it faces, each an
/// object or an area.
const CAMERA_FIELDS: [[Field; 9]; 4] = [
    camera_fields(Field::PlaceObject, Field::LookObject),
    camera_fields(Field::EffectArea, Field::LookObject),
    camera_fields(Field::PlaceObject, Field::LookArea),
    camera_fields(Field::EffectArea, Field::LookArea),
];

const fn camera_fields(place: Field, faced: Field) -> [Field; 9] {
    use Field as F;
    [
        F::EffectPlayers,
        F::PlaceAtArea,
        place,
        F::LookAtArea,
        faced,
        F::FirstBox,
        F::SecondBox,
        F::ScrollSpeed,
        F::Zoom,
    ]
}

/// The place of effect `e`'s fields in [`CAMERA_FIELDS`].
fn camera(e: &scenario::triggers::Effect<'_>) -> usize {
    let at = usize::from(e.flags.flare_at_object != 0) + 2 * usize::from(e.flags.flag_189 != 0);
    assert!(at < CAMERA_FIELDS.len(), "one of the four");
    assert_eq!(CAMERA_FIELDS[at][0], Field::EffectPlayers, "the players first");
    at
}

/// The caption of a field only this page has, and how it steps, for an effect of `category` and
/// `kind` (`Field::spec`); the strings are 0x76a3, 0x76ae, 0x77bc to 0x77be, 0x504e, 0x5056,
/// 0x769e, 0x505c, 0x77bf, 0x77c3, 0x505d, 0x7699, 0x76fc, 0x76fd, 0x7c75 to 0x7c77, 0x5057 and
/// 0x5058.
pub(super) fn spec(field: Field, (category, kind): (u32, u32)) -> (&'static str, Kind) {
    use Field as F;
    use Kind as K;
    let spec = match field {
        F::ClearText => ("Clear", K::Toggle),
        F::PlaceAtArea | F::LookAtArea | F::GameAtArea => ("Use Area", K::Toggle),
        F::LookArea if category == 2 => ("Face Camera", K::Reference(Pool::Area)),
        F::LookObject if category == 2 => ("Face Camera", K::Reference(Pool::Object)),
        F::LookArea | F::GameArea => ("Area", K::Reference(Pool::Area)),
        F::LookObject | F::GameObject => ("Object", K::Reference(Pool::Object)),
        F::FirstBox if category == 2 => ("Follow", K::Toggle),
        F::FirstBox => ("Attack", K::Toggle),
        F::SecondBox if category == 2 => ("Track", K::Toggle),
        F::SecondBox => ("Favorites", K::Toggle),
        F::AiAdd | F::TechAdd => ("Add", K::Toggle),
        F::ScrollSpeed if category == 4 => ("Camera Scroll Speed", K::Info),
        F::ScrollSpeed => ("Scroll Speed", K::Info),
        F::Zoom => ("Zoom Level", K::Info),
        F::UsePercent if kind == 11 => ("Snap", K::Toggle),
        F::UsePercent => ("Use Percent", K::Toggle),
        F::AiToggle => ("AI Toggle", K::Names(&combos::AI_TOGGLES)),
        F::AiOn => ("On", K::Toggle),
        F::FavoriteAir => ("Favorite Air", K::Lines(combos::Which::Air)),
        F::FavoriteLand => ("Favorite Land", K::Lines(combos::Which::Land)),
        F::FavoriteSea => ("Favorite Sea", K::Lines(combos::Which::Sea)),
        F::GroupAdd => ("Objects To Add", K::Reference(Pool::Object)),
        F::GroupRemove => ("ObjectsAdded", K::Reference(Pool::Object)),
        _ => ("", K::Info),
    };
    assert!(!spec.0.is_empty(), "a field of the effect page");
    assert!(field.pool() == Pool::Effect, "an effect's");
    spec
}

/// The rows of effect `at` after its name.
pub(super) fn rows(
    lists: &Lists<'_>,
    at: usize,
    techs: &TechLists,
    rows: &mut Vec<Result<Field, Text>>,
) {
    use Field as F;
    let Some(e) = lists.effects.get(at) else { return };
    rows.push(Ok(F::Category));
    let w = &e.words;
    let kind = effect_kind(lists, at);
    let (fields, texts): (&[Field], &[Text]) = match (w.category, kind) {
        (1, 5) => (&[F::EffectObject, F::TargetObject, F::Order], &[]),
        (1, 6) => (&[F::EffectObject, F::SecondObject, F::Order], &[]),
        (1, 7) => (&[F::EffectObject, F::Behaviour], &[]),
        (1, 8 | 12) => (&ATTRIBUTE_FIELDS, &[]),
        (1, 9) => (&[F::EffectObject, F::OwnerPlayers], &[]),
        (1, 10) => (&[F::EffectObject], &[Text::ObjectName]),
        (1, 11) => (&[F::EffectObject, F::AttributeValue, F::UsePercent], &[]),
        (1, _) => (&[F::EffectObject, F::EffectArea], &[]),
        (2, 1) => (&CAMERA_FIELDS[camera(e)], &[]),
        (2, 11) if e.flags.flare_at_object != 0 => {
            (&[F::EffectPlayers, F::PlaceAtArea, F::EffectArea], &[])
        }
        (2, 11) => (&[F::EffectPlayers, F::PlaceAtArea, F::PlaceObject], &[]),
        (2, 3) => (&[F::EffectPlayers, F::EffectOtherPlayers, F::EffectStance], &[]),
        (2, 4) => (&[F::EffectPlayers, F::Resource, F::ResourceOperation, F::ResourceAmount], &[]),
        (2, 5) => (&[F::EffectPlayers, F::Tech, F::TechAdd], &[]),
        (2, 6) => (&[F::EffectPlayers, F::CivilizationPoints], &[]),
        (6, 5) => {
            rows.push(Ok(F::EffectKind));
            rows.extend([F::EffectPlayers, F::AiVariable].map(Ok));
            if let Some(ranges) = ai_ranges(lists, at, techs) {
                let [first, second, third] = &ranges.groups;
                rows.extend(first.iter().map(|_| Ok(F::AiFirstRange)));
                rows.extend(second.iter().map(|_| Ok(F::AiSecondRange)));
                rows.extend(third.iter().map(|_| Ok(F::AiFraction)));
            }
            return;
        }
        (6, 0 | 1) => {
            rows.push(Ok(F::EffectKind));
            rows.extend([F::EffectPlayers, F::LookAtArea].map(Ok));
            let place = if e.flags.flag_189 != 0 { F::LookArea } else { F::LookObject };
            rows.extend([place, F::FirstBox].map(Ok));
            let rest: &[Field] =
                if kind == 0 { &[F::AiAdd] } else { &[F::SecondBox, F::GroupAdd, F::GroupRemove] };
            rows.extend(rest.iter().copied().map(Ok));
            return;
        }
        (6, 2 | 3) => (&[F::EffectPlayers, F::LookObject], &[]),
        (6, 4) => (&[F::EffectPlayers, F::AiToggle, F::AiOn], &[]),
        (6, 6) => (&[F::EffectPlayers, F::FavoriteAir, F::FavoriteLand, F::FavoriteSea], &[]),
        (2, _) | (6, _) => (&[F::EffectPlayers], &[]),
        (3, _) => (&[F::EffectTrigger], &[]),
        (4, 0) => (&[], &[Text::Sound]),
        (4, 1) if e.flags.clear_text != 0 => (&[F::TextSlot, F::ClearText], &[]),
        (4, 1) => (&[F::TextSlot, F::ClearText], &[Text::Replacement]),
        (4, 2) => (
            &[F::MediaPlayers, F::Duration, F::EffectObject, F::ScrollSpeed],
            &[Text::Message, Text::Sound],
        ),
        (4, 3) => (&[F::MediaPlayers, F::Duration], &[Text::Message]),
        (4, _) => (&[F::Duration], &[Text::Message]),
        (5, 0) => (&[F::GameValue], &[]),
        (5, 4) => (&[F::CinematicSpeed], &[]),
        (5, 1) => (&[F::GameValue2], &[]),
        (5, 2 | 3) if e.flags.game_at_area != 0 => {
            (&[F::Calamity, F::GameAtArea, F::GameArea], &[])
        }
        (5, 2 | 3) => (&[F::Calamity, F::GameAtArea, F::GameObject], &[]),
        (5, 6) => (&[F::Weather], &[]),
        _ => (&[], &[]),
    };
    if w.category > 0 {
        rows.push(Ok(F::EffectKind));
    }
    rows.extend(fields.iter().copied().map(Ok));
    rows.extend(texts.iter().copied().map(Err));
    assert!(rows.len() >= 2, "the name and the category");
    assert!(w.category <= 6 || fields.is_empty(), "fields of a known category");
}

/// The lines of the military group's two lists: the objects effect `at` does not hold yet, or
/// those it holds, each by its place in the pool; `<NONE>` (0) is in neither (00573c90).
pub(super) fn group_lines(
    lists: &Lists<'_>,
    at: usize,
    field: Field,
) -> Option<Vec<(u32, String)>> {
    let held = lists.groups.get(at)?;
    let wanted = field == Field::GroupRemove;
    let objects = 1..lists.count(Pool::Object) + Pool::Object.built_in();
    let lines: Vec<(u32, String)> = objects
        .filter(|object| held.contains(object) == wanted)
        .map(|object| (object, clip(&lists.listed_name(Pool::Object, object))))
        .collect();
    assert!(matches!(field, Field::GroupAdd | Field::GroupRemove), "one of the two lists");
    assert!(lines.iter().all(|line| line.0 > 0), "none of them <NONE>");
    Some(lines)
}

/// Moves `object` from the list `field` of effect `at` to the other; whether it was in it.
pub(super) fn move_object(lists: &mut Lists<'_>, at: usize, field: Field, object: u32) -> bool {
    let listed = group_lines(lists, at, field)
        .is_some_and(|lines| lines.iter().any(|line| line.0 == object));
    let Some(held) = lists.groups.get_mut(at).filter(|_| listed) else { return false };
    if field == Field::GroupAdd {
        let before = held.iter().position(|other| object < *other).unwrap_or(held.len());
        held.insert(before, object);
    } else {
        held.retain(|other| *other != object);
    }
    assert_eq!(held.contains(&object), field == Field::GroupAdd, "in the other list");
    assert!(object > 0, "not <NONE>");
    true
}

/// Puts the sliders an AI variable shows at their least, as choosing the attribute does
/// (`ShowAttributeRanges` 0057d409), and the effect's numbers with them.
pub(super) fn start_sliders(lists: &mut Lists<'_>, at: usize, techs: &TechLists) {
    let Some(ranges) = ai_ranges(lists, at, techs).cloned() else { return };
    let Some(effect) = lists.effects.get_mut(at) else { return };
    let [first, second, third] = ranges.groups.map(|group| group.map(|g| g.minimum));
    if let Some(least) = first {
        effect.field_114 = word(least);
    }
    if let Some(least) = second {
        effect.field_118 = word(least);
    }
    if let Some(least) = third {
        #[allow(clippy::cast_precision_loss, reason = "a slider's position")]
        let fraction = least as f32 / ranges.divisor as f32;
        effect.ai_fraction = fraction;
    }
    assert!(ranges.divisor != 0, "a divisor");
    assert!(effect.ai_fraction.is_finite(), "a fraction");
}

#[cfg(test)]
mod tests {
    use super::super::{TechLists, choose_line, combo_lines, shown, step_field, value};
    use super::*;
    use crate::editor::triggers::empty_chunk;

    fn fields(lists: &Lists<'_>) -> Vec<Field> {
        let mut found = Vec::new();
        rows(lists, 0, &TechLists::default(), &mut found);
        found.into_iter().flatten().collect()
    }

    /// The military group's objects move between its two lists, the effect's kept in the
    /// objects' order, and the chunk written holds them.
    #[test]
    fn the_military_group_takes_objects_in_order() {
        let chunk = empty_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        for _ in 0..3 {
            assert!(lists.add(Pool::Object, b"<NONE>\0<1:<NONE> Exists>"), "an object");
        }
        assert!(lists.add(Pool::Effect, b"group"), "an effect");
        (lists.effects[0].words.category, lists.effects[0].ai_kind) = (6, 1);
        let techs = TechLists::default();
        assert!(fields(&lists).contains(&Field::GroupAdd), "the group's lists");
        let listed = |lists: &mut Lists<'_>, field| {
            let lines = combo_lines(lists, 0, field, &techs).unwrap();
            lines.into_iter().map(|line| line.0).collect::<Vec<u32>>()
        };
        let all = listed(&mut lists, Field::GroupAdd);
        assert!(all.len() >= 3 && !all.contains(&0), "every object but <NONE>");
        let (low, high) = (all[0], all[2]);
        assert!(choose_line(&mut lists, 0, Field::GroupAdd, (high, &techs)));
        assert!(choose_line(&mut lists, 0, Field::GroupAdd, (low, &techs)));
        assert!(!choose_line(&mut lists, 0, Field::GroupAdd, (low, &techs)), "once");
        assert_eq!(listed(&mut lists, Field::GroupRemove), [low, high], "in the objects' order");
        let written = lists.write().unwrap();
        let mut read = Lists::read(&written).unwrap();
        assert_eq!(read.groups[0], [low, high], "kept in the file");
        assert!(choose_line(&mut read, 0, Field::GroupRemove, (low, &techs)));
        assert_eq!(read.groups[0], [high], "and taken out again");
    }

    /// The camera's and a calamity's places write the words their radios choose, and the box
    /// turned shows the other combo box.
    #[test]
    fn the_use_area_boxes_choose_the_word_written() {
        let chunk = empty_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        assert!(lists.add(Pool::Effect, b"place"), "an effect");
        let techs = TechLists::default();
        let e = &mut lists.effects[0];
        (e.words.category, e.words.player_kind_stored, e.words.player_kind) = (2, 1, 1);
        let (at_area, faces_area) = (e.flags.flare_at_object, e.flags.flag_189);
        let shows = |lists: &Lists<'_>, area: Field| fields(lists).contains(&area);
        assert_eq!(shows(&lists, Field::EffectArea), at_area != 0);
        assert!(step_field(&mut lists, 0, Field::PlaceAtArea, 1, &techs));
        assert_eq!(shows(&lists, Field::EffectArea), at_area == 0, "the other combo box");
        assert!(step_field(&mut lists, 0, Field::LookAtArea, 1, &techs));
        assert_eq!(shows(&lists, Field::LookArea), faces_area == 0);
        assert!(step_field(&mut lists, 0, Field::Zoom, 200, &techs), "the zoom slid");
        assert_eq!(lists.effects[0].field_118, 0x65, "to its end");
        lists.effects[0].words.category = 4;
        assert!(step_field(&mut lists, 0, Field::ScrollSpeed, -200, &techs), "a dialogue's speed");
        assert_eq!(lists.effects[0].field_114, u32::MAX, "its first place is -1");
        assert_eq!(shown(&mut lists, 0, Field::ScrollSpeed, &techs), "Off");
        assert!(step_field(&mut lists, 0, Field::ScrollSpeed, 200, &techs));
        assert_eq!(lists.effects[0].field_114, 10, "its last, 11, is 10");
        let words = lists.effects[0].words;
        (lists.effects[0].words.category, lists.effects[0].words.game_kind) = (5, 2);
        lists.effects[0].flags.game_at_area = 1;
        assert_eq!(fields(&lists).last(), Some(&Field::GameArea), "the calamity's area");
        assert!(step_field(&mut lists, 0, Field::GameArea, 1, &techs));
        assert_ne!(lists.effects[0].words.game_area, words.game_area, "its own word");
        assert_eq!(lists.effects[0].words.area, words.area, "not the camera's");
        assert_eq!(value(&mut lists, 0, Field::GameAtArea), Some(1));
    }
}
