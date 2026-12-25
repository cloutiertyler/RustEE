//! The triggers of a running game written into its file's scenario chunk, as the original's
//! saved game holds them (`EEScenarioManager::Save` 005a4aca, `notes/scenario-triggers-format.md`
//! 8): the records as the file had them with what play changed put in (each trigger's switches
//! and hold timer, each object's members, the queue, the clocks, the messages waiting, the
//! briefing's pages), and the copies of the effects to run again on loading
//! (`game::triggers::extra`).

use crate::editor::triggers::{Lists, new_effect};
use game::triggers::{Triggers, extra};
use scenario::triggers as file;

/// The briefing pages' text slots: briefing, history, hints (`sim::Story::pages`).
const PAGE_SLOTS: [usize; 3] = [5, 2, 1];

/// The bytes of page text `page`, which the effects' texts were added to (or cleared) while
/// the game ran, each on a new line. A text that reads as UTF-8 is its own bytes; one with
/// characters the port could not read is put together again from the file's own text `before`
/// and the `effects`' texts. `None` when those do not make it.
fn page_bytes(page: &str, before: &[u8], effects: &[file::Effect<'_>]) -> Option<Vec<u8>> {
    if !page.contains(char::REPLACEMENT_CHARACTER) {
        return Some(page.as_bytes().to_vec());
    }
    let bare = |bytes: &[u8]| {
        let end = bytes.iter().rposition(|b| *b != 0).map_or(0, |at| at + 1);
        bytes[..end].to_vec()
    };
    let start = crate::triggers::text(before);
    let (mut made, mut rest) = match page.strip_prefix(start.as_str()) {
        Some(rest) => (bare(before), rest),
        None => (Vec::new(), page),
    };
    // Each step takes at least the new line from what is left.
    for _ in 0..page.len() {
        if rest.is_empty() {
            break;
        }
        let line = rest.strip_prefix('\n')?;
        let texts = effects.iter().map(|e| (crate::triggers::text(e.texts.replacement), e));
        let fits = texts.filter(|(text, _)| line.starts_with(text.as_str()));
        let (text, effect) = fits.max_by_key(|(text, _)| text.len())?;
        made.push(b'\n');
        made.extend(bare(effect.texts.replacement));
        rest = &line[text.len()..];
    }
    assert!(rest.is_empty(), "the whole page");
    assert_eq!(String::from_utf8_lossy(&made), page, "the same words");
    Some(made)
}

/// The effect a recorded copy saves as: the effect it copies with what the copy changed.
fn saved_copy<'a>(copy: &extra::Extra, effects: &[file::Effect<'a>]) -> Option<file::Effect<'a>> {
    let at = copy.effect.checked_sub(file::BUILT_IN_EFFECTS);
    let source = at.and_then(|at| effects.get(at as usize)).cloned();
    let saved = match copy.change {
        extra::Change::Whole => source?,
        extra::Change::Class { owner, class, attribute, operation, amount } => {
            let mut made = new_effect(0, &[]);
            let words = &mut made.words;
            (words.category, words.object_kind) = (1, 8);
            (words.attribute, words.attribute_operation) = (attribute, operation);
            words.attribute_value = amount;
            (words.field_11c, words.field_150) = (u32::from(owner), u32::from(class));
            made
        }
        extra::Change::Population { player, amount } => {
            let mut made = source?;
            made.words.players = extra::spec_of(player);
            (made.words.resource_operation, made.words.resource_amount) = (0, amount);
            made
        }
        extra::Change::Player { player } => {
            let mut made = source?;
            made.words.players = extra::spec_of(player);
            made
        }
    };
    assert!(matches!(saved.words.category, 1 | 2 | 6), "the categories recorded");
    assert!(saved.words.field_154 == u32::MAX || saved.words.category != 1, "no unit named");
    Some(saved)
}

/// The messages waiting, as their effects and units make them
/// (`EESMEffect::Execute`, the message branch). The sound is the effect's own name **[port: the
/// original puts the language's folder before it]**.
fn messages<'a>(
    triggers: &Triggers<'_>,
    effects: &[file::Effect<'a>],
    world: &game::world::World<'_>,
) -> Vec<file::DialogMessage<'a>> {
    let waiting = triggers.dialogs().0;
    let made: Vec<file::DialogMessage<'a>> = waiting
        .iter()
        .filter_map(|dialog| {
            let at = dialog.effect.checked_sub(file::BUILT_IN_EFFECTS)? as usize;
            let effect = effects.get(at)?;
            let unit = world.unit(dialog.unit).filter(|_| dialog.unit != 0);
            Some(file::DialogMessage {
                text: effect.texts.message,
                word_30: unit.map_or(0, |u| u32::from(u.class)),
                text_18: effect.texts.sound,
                word_34: effect.duration_seconds.wrapping_mul(1000),
                word_38: unit.map_or(0, |u| u.id),
                word_2c: unit.map_or(u32::MAX, |_| effect.field_114),
                flag_3c: u8::from(dialog.cinematic),
            })
        })
        .collect();
    assert!(made.len() <= waiting.len(), "a message each at most");
    assert!(made.iter().all(|m| m.flag_3c <= 1), "a flag");
    made
}

/// The scenario chunk `body` with the progress of `triggers`, which were loaded from it, in
/// `world`, and the briefing's `pages` as they read now.
pub fn saved_chunk(
    triggers: &Triggers<'_>,
    world: &game::world::World<'_>,
    pages: &[String; 3],
    body: &[u8],
) -> Result<Vec<u8>, String> {
    let mut lists = Lists::read(body)?;
    for (trigger, index) in lists.triggers.iter_mut().zip(0u32..) {
        let now = triggers.trigger(index).ok_or("another scenario's triggers")?;
        (trigger.active, trigger.fired) = (u8::from(now.active), u8::from(now.fired));
        trigger.hold_start_ms = now.hold_start_ms;
    }
    // Each object's list as `EESMObject::Save` writes it (`+0x1c`, whatever `+0x80` says): a
    // frozen object's members, and a dynamic one's last listing where the port keeps it (the
    // objects an AI effect aims by, up to their room); any other keeps the file's.
    let members: Vec<(bool, Option<Vec<u8>>)> = (0..lists.objects.len())
        .zip(file::BUILT_IN_OBJECTS..)
        .map(|(_, index)| {
            let Some(object) = triggers.object_record(index) else { return (false, None) };
            let kept = object.frozen || object.listing_room > 0;
            let ids = triggers.object_members(index);
            (object.frozen, kept.then(|| ids.iter().flat_map(|id| id.to_le_bytes()).collect()))
        })
        .collect();
    for (object, (frozen, ids)) in lists.objects.iter_mut().zip(&members) {
        object.frozen = u8::from(*frozen);
        if let Some(ids) = ids {
            object.unit_ids = file::UnitIds::encode_borrowed(ids);
        }
    }
    assert!(members.iter().all(|(frozen, ids)| !frozen || ids.is_some()), "a frozen list");
    lists.pending = triggers
        .queued()
        .iter()
        .map(|p| file::Pending {
            effect: p.effect,
            due_ms: p.due_ms,
            cinematic: u8::from(p.cinematic),
        })
        .collect();
    // The original's file would hold every copy, and the game started from it would run them all.
    if triggers.report().extras_full > 0 {
        return Err("more trigger effects have run than a saved game keeps".to_owned());
    }
    let copies = triggers.extras().iter().filter_map(|copy| saved_copy(copy, &lists.effects));
    let copies: Vec<file::Effect<'_>> = copies.collect();
    lists.extra.extend(copies);
    let waiting = messages(triggers, &lists.effects, world);
    let mut framed = vec![0u8; file::DialogMessages::bytes_for(&waiting)];
    lists.summary.dialog = file::DialogMessages::encode(&waiting, &mut framed);
    lists.summary.clock_ms = triggers.clock_ms();
    lists.summary.pass_ms = triggers.pass_ms();
    let paged: [Option<Vec<u8>>; 3] = core::array::from_fn(|at| {
        let before = lists.summary.texts[PAGE_SLOTS[at]];
        let changed = crate::triggers::text(before) != pages[at];
        changed.then(|| page_bytes(&pages[at], before, &lists.effects)).flatten()
    });
    for (slot, page) in PAGE_SLOTS.into_iter().zip(&paged) {
        lists.summary.texts[slot] = page.as_deref().unwrap_or(lists.summary.texts[slot]);
    }
    let written = lists.write()?;
    assert!(Lists::read(&written).is_ok(), "the chunk reads back");
    assert!(lists.extra.len() >= lists.summary.extra as usize, "the file's copies are kept");
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::{new_effect, page_bytes};

    /// A page effects added to saves as the file's bytes with each text on a new line, though
    /// the port could not read some of its characters; a page of words not in the file has
    /// nothing to save it from.
    #[test]
    fn a_page_s_bytes_come_back() {
        let mut effect = new_effect(4, &[]);
        effect.texts.replacement = b"Prot\xe9gez le pont\0";
        let effects = [effect];
        assert_eq!(page_bytes("Hold.\nMore", b"Hold.", &effects).unwrap(), b"Hold.\nMore");
        assert_eq!(page_bytes("", b"Hold.", &effects).unwrap(), b"", "a cleared page");
        let added = "Hold.\nProt\u{fffd}gez le pont";
        let wanted: &[u8] = b"Hold.\nProt\xe9gez le pont";
        assert_eq!(page_bytes(added, b"Hold.\0", &effects).unwrap(), wanted);
        let cleared = "\nProt\u{fffd}gez le pont";
        assert_eq!(page_bytes(cleared, b"Hold.", &effects).unwrap(), &wanted[5..]);
        assert_eq!(page_bytes("Elsewhere\u{fffd}", b"Hold.", &effects), None);
    }
}
