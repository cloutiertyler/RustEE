//! The condition page's and the effect pages' default names: `EESETSCondition::UpdateDefaultName`
//! 0056f1b0 and the `UpdateDefaultName` of each effect sub-screen (`EESETSETObject` 00579072,
//! `EESETSETPlayer` 0057a43f, `EESETSETTrigger` 0057ebe1, `EESETSETMedia` 005767c5,
//! `EESETSETGame` 00574ac4, `EESETSETAI` 005736d9), which `EESETSEffect::UpdateDefaultName`
//! 00573141 picks by the effect's category (its page's `+0xc`, then the sub-screen's vtable `+0x18`).
//!
//! **The original [sure for what is cited; read from the nine functions, the strings from
//! `Language.dll` and the separators from `Empire Earth.exe`].** Each rebuilds the record's name
//! when it opens with `<`, and writes it back into the name's edit box (`PTR_00823350`). The name
//! is `<` and `>` around the first word of the kind's string (the text up to its first space,
//! `PTR_0082399c` and `PTR_008245cc`) and what the kind adds:
//!
//! - **Condition** (string 0x7272 plus the type): the player's text after a space for the types
//!   Player-Technology, Player-Diplomacy and Player-Attribute (3, 5 and 2); the trigger's name for
//!   Trigger-Attribute (4), joined without a space; and for Chat Message (7) `="` (`008acf18`),
//!   the message and `"`.
//! - **Object effect** (0x72a6 plus the kind): a space and the object's name (string 0x32c9,
//!   `<NONE>`, for none); Stance (7), Unit-Attribute (8) and Class-Attribute (12) then a second
//!   word, the behaviour (0x7323 plus its line), the attribute (0x71ac) or the class attribute
//!   (0x71c0). [sure for the spaces: the disassembly of 00579072 appends a space, the object and
//!   the `>` for the other kinds, and for 7, 8 and 12 the chain `" "`, object, `" "`, second
//!   word, `>`, the `" "` being `008a4d8c`.]
//! - **Trigger effect**: the trigger's name (`<NONE>` for none), a space and the state (0x73d2
//!   plus the kind), joined by `<%s %s>`'s pieces exactly as the call's list gives them.
//! - **Player effect** (0x730c plus the kind): the first word, a space and the player's text, a
//!   space and what the kind adds: Diplomacy (3) the other player's text, a space and the
//!   stance; Set-Attribute Level (4) the attribute; Modify-Tech-Tree (5) ` + ` (`008ad8dc`) or
//!   ` - ` (`008ad8d8`) as the tech is granted or taken away, and the tech; Award-Civ-Points (6)
//!   the number; the others nothing. [sure for the pieces' order and the spaces: the
//!   disassembly of 0057a43f shows one chain, `<`, word, `" "`, player, `" "`, extra, `>`, so a
//!   kind that adds nothing keeps its space before the `>` and the tech's ` + ` follows a second
//!   space.]
//! - **Media, Game and AI effects** (0x7355, 0x7387 and 0x73fa plus the kind): the first word
//!   alone.
//!
//! The strings are the port's own tables, which hold the same words (`CONDITION_KINDS` and the
//! others, each cited with its string numbers).

use super::{
    AI_KINDS, CATEGORIES, CONDITION_KINDS, Choice, Editing, Field, GAME_KINDS, MEDIA_KINDS,
    OBJECT_KINDS, PLAYER_KINDS, TRIGGER_KINDS, effect_kind, player_spec, set_text, shown, text_of,
    value,
};
use crate::editor::combos::{self, TechLists};
use crate::editor::triggers::{Lists, Pool, bytes_of, latin};

/// The text up to the first space, or all of it.
fn first_word(text: &str) -> &str {
    let word = text.split(' ').next().unwrap_or(text);
    assert!(text.starts_with(word), "a prefix");
    assert!(!word.contains(' '), "one word");
    word
}

/// `body` in the brackets (`008ac900`, `008ac8fc`).
fn bracketed(body: &str) -> String {
    let name = format!("<{body}>");
    assert!(name.starts_with('<') && name.ends_with('>'), "bracketed");
    assert!(name.len() >= 2, "the brackets at least");
    name
}

/// What a condition's name is made from: its type's string, and the pieces the type reads.
#[derive(Clone, Copy, Debug)]
pub(super) struct ConditionParts<'a> {
    pub kind: u32,
    pub kind_text: &'a str,
    pub player: &'a str,
    pub trigger: &'a str,
    pub message: &'a str,
}

/// The default name of a condition (`UpdateDefaultName` 0056f1b0).
pub(super) fn condition(parts: ConditionParts<'_>) -> String {
    let mut body = first_word(parts.kind_text).to_owned();
    if matches!(parts.kind, 2 | 3 | 5) {
        body.push(' ');
        body.push_str(parts.player);
    }
    if parts.kind == 4 {
        body.push_str(parts.trigger);
    }
    if parts.kind == 7 {
        body.push_str("=\"");
        body.push_str(parts.message);
        body.push('"');
    }
    assert!(body.starts_with(first_word(parts.kind_text)), "the word first");
    bracketed(&body)
}

/// The default name of a Media, Game or AI effect: the first word of its kind (`005767c5`,
/// `00574ac4`, `005736d9`).
pub(super) fn kind_only(kind_text: &str) -> String {
    bracketed(first_word(kind_text))
}

/// The default name of an object effect (`UpdateDefaultName` 00579072): the first word, the
/// object, and for kinds 7, 8 and 12 the `detail` after it.
pub(super) fn object_effect(kind: u32, kind_text: &str, object: &str, detail: &str) -> String {
    let mut body = format!("{} {object}", first_word(kind_text));
    if matches!(kind, 7 | 8 | 12) {
        body.push(' ');
        body.push_str(detail);
    }
    assert!(kind <= 12, "an object action");
    bracketed(&body)
}

/// The default name of a trigger effect (`UpdateDefaultName` 0057ebe1).
pub(super) fn trigger_effect(trigger: &str, state: &str) -> String {
    bracketed(&format!("{trigger} {state}"))
}

/// The default name of a player effect (`UpdateDefaultName` 0057a43f).
pub(super) fn player_effect(kind_text: &str, player: &str, extra: &str) -> String {
    // The pieces are `<`, the word, a space, the player, a space, the extra and `>`, always
    // (`UpdateDefaultName` 0057a43f's one chain of six `operator+`), so a kind that adds
    // nothing leaves its space before the `>`.
    let body = format!("{} {player} {extra}", first_word(kind_text));
    assert!(body.ends_with(extra), "the extra last");
    bracketed(&body)
}

/// The condition's or effect's default name from its record, none when the pool has none, the
/// record is missing, its name does not open with `<`, or it is the Always True or Exists
/// condition (an object's own, named with it by `object_name`).
pub(super) fn default_name(
    lists: &mut Lists<'_>,
    (pool, at): (Pool, usize),
    techs: &TechLists,
) -> Option<String> {
    assert!(at < 1 << 20, "a record");
    match pool {
        Pool::Condition => {
            let c = lists.conditions.get(at)?;
            let (kind, opens) = (c.kind, c.name.first() == Some(&b'<'));
            if !opens || !(2..=7).contains(&kind) {
                return None;
            }
            let player = player_spec(value(lists, at, Field::Players)?);
            let trigger_at = value(lists, at, Field::ConditionTrigger)?;
            let trigger = lists.name(Pool::Trigger, trigger_at);
            let message = latin(text_of(lists, Pool::Condition, at, super::Text::Chat));
            let parts = ConditionParts {
                kind,
                kind_text: CONDITION_KINDS[kind as usize],
                player: &player,
                trigger: &trigger,
                message: &message,
            };
            Some(condition(parts))
        }
        Pool::Effect => effect(lists, at, techs),
        _ => None,
    }
}

fn effect(lists: &mut Lists<'_>, at: usize, techs: &TechLists) -> Option<String> {
    let e = lists.effects.get(at)?;
    if e.name.first() != Some(&b'<') {
        return None;
    }
    let (category, tech_grant) = (e.words.category, e.flags.tech_mode != 0);
    let kind = effect_kind(lists, at);
    let at_kind = |names: &'static [&'static str]| names.get(kind as usize).copied();
    let name = match category {
        1 => {
            let object_at = value(lists, at, Field::EffectObject)?;
            let object = lists.name(Pool::Object, object_at);
            let detail = match kind {
                7 => value(lists, at, Field::Behaviour)
                    .and_then(|v| combos::STANCES.get(v as usize))
                    .copied(),
                8 => value(lists, at, Field::EffectAttribute)
                    .and_then(|v| combos::OBJECT_ATTRIBUTES.get(v as usize))
                    .copied(),
                12 => value(lists, at, Field::EffectAttribute)
                    .and_then(|v| combos::CLASS_ATTRIBUTES.get(v as usize))
                    .copied(),
                _ => Some(""),
            };
            object_effect(kind, at_kind(&OBJECT_KINDS)?, &object, detail.unwrap_or(""))
        }
        2 => {
            let player = player_spec(value(lists, at, Field::EffectPlayers)?);
            let extra = match kind {
                3 => {
                    let other = player_spec(value(lists, at, Field::EffectOtherPlayers)?);
                    let stance = shown(lists, at, Field::EffectStance, techs);
                    format!("{other} {stance}")
                }
                4 => shown(lists, at, Field::Resource, techs),
                5 => {
                    let sign = if tech_grant { " + " } else { " - " };
                    format!("{sign}{}", shown(lists, at, Field::Tech, techs))
                }
                6 => shown(lists, at, Field::CivilizationPoints, techs),
                _ => String::new(),
            };
            player_effect(at_kind(&PLAYER_KINDS)?, &player, &extra)
        }
        3 => {
            let trigger_at = value(lists, at, Field::EffectTrigger)?;
            let trigger = lists.name(Pool::Trigger, trigger_at);
            trigger_effect(&trigger, at_kind(&TRIGGER_KINDS)?)
        }
        4 => kind_only(at_kind(&MEDIA_KINDS)?),
        5 => kind_only(at_kind(&GAME_KINDS)?),
        6 => kind_only(at_kind(&AI_KINDS)?),
        _ => return None,
    };
    assert!((category as usize) < CATEGORIES.len(), "a known category");
    Some(name)
}

impl Editing {
    /// Rebuilds the default name of the condition or effect picked from what its record holds
    /// when the name opens with `<` (`UpdateDefaultName`, which each page's
    /// `UpdateControlsFromData` ends with). Whether the name changed.
    pub(in crate::editor) fn rename_default_statement(
        &mut self,
        choice: &Choice,
        techs: &TechLists,
    ) -> bool {
        let pool = choice.pool();
        if pool != Pool::Condition && pool != Pool::Effect {
            return false;
        }
        let at =
            choice.picked[pool.slot()].min(self.trigger_count(pool).saturating_sub(1)) as usize;
        let Some(body) = self.triggers.as_deref() else { return false };
        let Ok(mut lists) = Lists::read(body) else { return false };
        let Some(name) = default_name(&mut lists, (pool, at), techs) else { return false };
        let bytes = bytes_of(&name);
        if text_of(&lists, pool, at, super::Text::Name) == bytes.as_slice() {
            return false;
        }
        self.edit_triggers(
            move |_| bytes,
            move |lists, typed| set_text(lists, pool, at, super::Text::Name, typed),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The condition's name is the first word of its type and what the type adds, as
    /// 0056f1b0 builds it: the player after a space for types 2, 3 and 5, the trigger's name
    /// joined on for type 4 and the message in quotes for type 7.
    #[test]
    fn a_condition_is_named_for_its_type() {
        let parts = |kind: u32| ConditionParts {
            kind,
            kind_text: CONDITION_KINDS[kind as usize],
            player: "Player 1",
            trigger: "Door",
            message: "hi",
        };
        assert_eq!(condition(parts(2)), "<Player-Attribute Player 1>");
        assert_eq!(condition(parts(3)), "<Player-Technology Player 1>");
        assert_eq!(condition(parts(5)), "<Player-Diplomacy Player 1>");
        assert_eq!(condition(parts(4)), "<Trigger-Door>");
        assert_eq!(condition(parts(6)), "<Game-Attribute>");
        assert_eq!(condition(parts(7)), "<Chat=\"hi\">");
    }

    /// The media, game and AI effects are their kind's first word alone.
    #[test]
    fn media_game_and_ai_effects_are_named_for_their_kind() {
        assert_eq!(kind_only(MEDIA_KINDS[0]), "<Play>");
        assert_eq!(kind_only(GAME_KINDS[1]), "<Day/Night>");
        assert_eq!(kind_only(AI_KINDS[0]), "<Modify>");
    }

    /// An object effect names its object, and a second word for the three kinds that have one.
    #[test]
    fn an_object_effect_names_its_object_and_detail() {
        assert_eq!(object_effect(0, OBJECT_KINDS[0], "<NONE>", ""), "<Create <NONE>>");
        assert_eq!(object_effect(7, OBJECT_KINDS[7], "Gate", "Idle"), "<Stance Gate Idle>");
        assert_eq!(
            object_effect(8, OBJECT_KINDS[8], "Gate", "HitPoints"),
            "<Unit-Attribute Gate HitPoints>"
        );
        assert_eq!(object_effect(11, OBJECT_KINDS[11], "Gate", "ignored"), "<Face Gate>");
    }

    /// The trigger and player effects.
    #[test]
    fn trigger_and_player_effects_are_named_from_their_pieces() {
        assert_eq!(trigger_effect("Door", TRIGGER_KINDS[1]), "<Door Off>");
        assert_eq!(player_effect(PLAYER_KINDS[0], "Player 1", ""), "<Victory Player 1 >");
        assert_eq!(
            player_effect(PLAYER_KINDS[5], "World", " + Hunting"),
            "<Modify-Tech-Tree World  + Hunting>"
        );
    }

    /// The names come from the records: a condition of type 2 on the world, a player effect
    /// that grants a tech, and a name that does not open with `<` is left alone.
    #[test]
    fn default_names_are_built_from_the_record_and_only_for_bracketed_names() {
        use crate::editor::triggers::{empty_chunk, new_effect};
        let chunk = empty_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        assert!(lists.add(Pool::Condition, b"<Condition 1>"), "a condition");
        let techs = TechLists::default();
        lists.conditions[0].kind = 2;
        lists.conditions[0].players = 0;
        let name = default_name(&mut lists, (Pool::Condition, 0), &techs);
        assert_eq!(name.as_deref(), Some("<Player-Attribute World>"));
        lists.conditions[0].kind = 1;
        assert_eq!(default_name(&mut lists, (Pool::Condition, 0), &techs), None, "Exists is left");
        lists.conditions[0].name = b"mine";
        lists.conditions[0].kind = 2;
        assert_eq!(default_name(&mut lists, (Pool::Condition, 0), &techs), None, "not bracketed");
        let mut effect = new_effect(1, b"<Effect 1>");
        (effect.words.category, effect.words.media_kind) = (4, 2);
        lists.effects.push(effect);
        let name = default_name(&mut lists, (Pool::Effect, 0), &techs);
        assert_eq!(name.as_deref(), Some("<Send>"), "Send Dialogue");
        assert!(lists.add(Pool::Trigger, b"Door"), "a trigger");
        lists.effects[0].words.category = 3;
        lists.effects[0].words.trigger_kind = 3;
        let name = default_name(&mut lists, (Pool::Effect, 0), &techs);
        assert_eq!(name.as_deref(), Some("<Door Not Fired>"), "the trigger and a state");
    }
}
