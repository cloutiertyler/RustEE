//! Writing the scenario chunk (kind 6) back, in the layout [`super::read`] reads and
//! `EEScenarioManager::Save` (005a4aca) writes: the five pools, the queue, the list of
//! extra effects, then the tail. Every value is written as the file held it (the stance and the
//! player kind before the loader's adjustments, references and unit ids as their stored bytes),
//! so a chunk read and written again is the same bytes.
//!
//! The pools are given whole, in file order; their counts are the slices' lengths, so records
//! may be added and removed between reading and writing. The dialog messages waiting to show are
//! written from the summary, each as its restore reads it.

use super::{
    Area, Condition, ConditionReferences, Effect, EffectReferences, EffectWords, Object, Pending,
    RECORD_COUNT_MAX, SCENARIO_TEXTS, Summary, Trigger, UnitIds,
};
use crate::{Error, STRING_BYTES_MAX, index};

/// Every record of a chunk, by pool, in file order; built-in entries are not among them.
#[derive(Clone, Copy, Debug)]
pub struct Pools<'p, 'a> {
    pub triggers: &'p [Trigger<'a>],
    pub conditions: &'p [Condition<'a>],
    pub effects: &'p [Effect<'a>],
    pub objects: &'p [Object<'a>],
    pub areas: &'p [Area<'a>],
    pub pending: &'p [Pending],
    /// The recorded copies a saved game runs again.
    pub extra: &'p [Effect<'a>],
}

/// Writes the chunk of `pools` and `summary`'s tail into `output`; the summary's counts are
/// not used. Returns the bytes written.
pub fn write(
    pools: &Pools<'_, '_>,
    summary: &Summary<'_>,
    output: &mut [u8],
) -> Result<u32, Error> {
    let mut sink = Sink { output, at: 0 };
    sink.count(pools.triggers.len())?;
    pools.triggers.iter().try_for_each(|t| trigger(&mut sink, t))?;
    sink.count(pools.conditions.len())?;
    pools.conditions.iter().try_for_each(|c| condition(&mut sink, c))?;
    sink.count(pools.effects.len())?;
    pools.effects.iter().try_for_each(|e| effect(&mut sink, e))?;
    sink.count(pools.objects.len())?;
    pools.objects.iter().try_for_each(|o| object(&mut sink, o))?;
    sink.count(pools.areas.len())?;
    pools.areas.iter().try_for_each(|a| area(&mut sink, a))?;
    sink.count(pools.pending.len())?;
    for pending in pools.pending {
        sink.words(&[pending.effect, pending.due_ms])?;
        sink.byte(pending.cinematic)?;
    }
    sink.count(pools.extra.len())?;
    pools.extra.iter().try_for_each(|e| effect(&mut sink, e))?;
    tail(&mut sink, summary)?;
    assert!(index(sink.at) <= sink.output.len(), "inside the output");
    assert!(sink.at >= 4 * 7, "the seven counts at least");
    Ok(sink.at)
}

/// The bytes [`write`] writes for `pools` and `summary`, counted field by field, for sizing the
/// output.
pub fn bytes(pools: &Pools<'_, '_>, summary: &Summary<'_>) -> Result<u32, Error> {
    let text = |t: &[u8]| 4 + t.len() as u64 + 1;
    let mut total: u64 = 4 * 7;
    for t in pools.triggers {
        total += text(t.name) + text(t.description) + 4 + 4 * 3 + 8;
        total += t.conditions.bytes.len() as u64 + t.effects.bytes.len() as u64;
    }
    for c in pools.conditions {
        total += text(c.name) + text(c.description) + text(c.chat_text) + 4 * 16 + 6;
    }
    for e in pools.effects.iter().chain(pools.extra) {
        let texts = [e.texts.message, e.texts.text_64, e.texts.text_78, e.texts.object_name];
        let strings = texts.iter().map(|t| text(t)).sum::<u64>()
            + text(e.texts.sound)
            + text(e.texts.replacement);
        total += text(e.name) + text(e.description) + 4 + strings + 4 * 37 + 7 + 4 * 3 + 1;
        total += 4 * 3 + 4 + e.unit_ids.bytes.len() as u64 + 4 * 3 + 2 + 4 + 2;
    }
    for o in pools.objects {
        total += text(o.name) + 4 + o.unit_ids.bytes.len() as u64 + 1 + 4 * 6 + 1 + 4 * 15 + 5;
    }
    for a in pools.areas {
        total += text(a.name) + text(a.description) + 4 * 6 + 2 + 4 * 3;
    }
    total += 9 * pools.pending.len() as u64;
    total += 4 * 5 + 4 * 2 + summary.texts.iter().map(|t| text(t)).sum::<u64>() + 1 + 8 + 1 + 4;
    total += text(summary.localization) + text(summary.localization_2);
    for message in summary.dialog.iter() {
        total += text(message.text) + 4 + text(message.text_18) + 4 * 3 + 1;
    }
    assert!(total >= 4 * 7, "the counts at least");
    const { assert!(SCENARIO_TEXTS == 7, "seven texts measured") };
    u32::try_from(total).map_err(|_| Error::TooLarge)
}

/// Writes into the output in order, failing when it is full.
struct Sink<'o> {
    output: &'o mut [u8],
    at: u32,
}

impl Sink<'_> {
    fn bytes(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let length = u32::try_from(bytes.len()).map_err(|_| Error::TooLarge)?;
        let end = self.at.checked_add(length).ok_or(Error::TooLarge)?;
        let target = self.output.get_mut(index(self.at)..index(end)).ok_or(Error::OutputSmall)?;
        target.copy_from_slice(bytes);
        assert_eq!(target.len(), bytes.len(), "copied whole");
        self.at = end;
        assert!(index(self.at) <= self.output.len(), "inside the output");
        Ok(())
    }

    fn byte(&mut self, value: u8) -> Result<(), Error> {
        let before = self.at;
        self.bytes(&[value])?;
        assert_eq!(self.at, before + 1, "one byte");
        Ok(())
    }

    fn word(&mut self, value: u32) -> Result<(), Error> {
        let before = self.at;
        self.bytes(&value.to_le_bytes())?;
        assert_eq!(self.at, before + 4, "one word");
        Ok(())
    }

    fn words(&mut self, values: &[u32]) -> Result<(), Error> {
        assert!(values.len() <= 64, "a short run");
        let before = self.at;
        values.iter().try_for_each(|value| self.word(*value))?;
        assert_eq!(index(self.at - before), 4 * values.len(), "every word");
        Ok(())
    }

    fn float(&mut self, value: f32) -> Result<(), Error> {
        // The bits as they are, so a NaN's payload survives.
        self.word(value.to_bits())?;
        assert!(self.at >= 4, "a word written");
        Ok(())
    }

    /// A list's count, refused above what the reader takes.
    fn count(&mut self, count: usize) -> Result<(), Error> {
        let count = u32::try_from(count).ok().filter(|c| *c <= RECORD_COUNT_MAX);
        let count = count.ok_or(Error::Malformed)?;
        self.word(count)?;
        assert!(count <= RECORD_COUNT_MAX, "a count the reader takes");
        Ok(())
    }

    /// A string as `UWideString::Save` writes it: its length with the NUL, the bytes, the NUL.
    fn text(&mut self, text: &[u8]) -> Result<(), Error> {
        let length = u32::try_from(text.len()).map_err(|_| Error::TooLarge)? + 1;
        if length > STRING_BYTES_MAX {
            return Err(Error::Malformed);
        }
        self.word(length)?;
        self.bytes(text)?;
        self.byte(0)?;
        assert!(length <= STRING_BYTES_MAX, "a string the reader takes");
        Ok(())
    }
}

fn trigger(sink: &mut Sink<'_>, trigger: &Trigger<'_>) -> Result<(), Error> {
    let before = sink.at;
    sink.text(trigger.name)?;
    sink.text(trigger.description)?;
    sink.bytes(&[trigger.active, trigger.looping, trigger.fired, trigger.cinematic])?;
    sink.words(&[trigger.hold_seconds, trigger.hold_start_ms, trigger.id])?;
    let ConditionReferences { bytes: conditions } = &trigger.conditions;
    sink.word(trigger.conditions.remaining())?;
    sink.bytes(conditions)?;
    let EffectReferences { bytes: effects } = &trigger.effects;
    sink.word(trigger.effects.remaining())?;
    sink.bytes(effects)?;
    assert!(sink.at - before >= 4 * 2 + 4 + 4 * 3 + 4 * 2, "the fixed parts");
    assert!(index(sink.at) <= sink.output.len(), "inside the output");
    Ok(())
}

fn condition(sink: &mut Sink<'_>, c: &Condition<'_>) -> Result<(), Error> {
    let before = sink.at;
    sink.text(c.name)?;
    sink.text(c.description)?;
    sink.text(c.chat_text)?;
    let kinds = [c.kind, c.object, c.players, c.attribute, c.comparison, c.value, c.other_players];
    sink.words(&kinds)?;
    sink.words(&[c.other_attribute, c.epoch_or_tech, c.trigger])?;
    sink.bytes(&[c.test_active, c.test_fired, c.compare_players])?;
    sink.words(&[c.window_end_seconds, c.window_start_seconds, c.hour_bound])?;
    sink.bytes(&[c.test_difficulty, c.test_window, c.test_hour])?;
    sink.words(&[c.difficulty, c.stance_stored, c.id])?;
    assert!(sink.at - before >= 4 * 3 + 4 * 16 + 6, "the fixed parts");
    assert!(c.stance == c.stance_stored.min(1), "the clamp of what is stored");
    Ok(())
}

/// An effect's thirty-seven words in file order, the player kind as stored.
fn effect_words(w: &EffectWords) -> [u32; 37] {
    let words = [
        w.resource,
        w.stance,
        w.media_players,
        w.owner_players,
        w.players,
        w.other_players,
        w.media_kind,
        w.field_f4,
        w.player_kind_stored,
        w.trigger_kind,
        w.category,
        w.object_kind,
        w.tech_id,
        w.calamity_or_graphic,
        w.game_area,
        w.game_object,
        w.game_value,
        w.game_value_2,
        w.game_kind,
        w.text_slot,
        w.attribute,
        w.field_11c,
        w.field_150,
        w.field_154,
        w.attribute_operation,
        w.attribute_value,
        w.object,
        w.behaviour_kind,
        w.field_160,
        w.to_area,
        w.toward_object,
        w.civilization_points,
        w.resource_operation,
        w.resource_amount,
        w.area,
        w.place_object,
        w.trigger,
    ];
    assert_eq!(words[10], w.category, "the category in its place");
    assert_eq!(words[36], w.trigger, "the trigger last");
    words
}

fn effect(sink: &mut Sink<'_>, e: &Effect<'_>) -> Result<(), Error> {
    let before = sink.at;
    sink.text(e.name)?;
    sink.text(e.description)?;
    sink.word(e.duration_seconds)?;
    let t = &e.texts;
    for text in [t.message, t.text_64, t.text_78, t.object_name, t.sound, t.replacement] {
        sink.text(text)?;
    }
    sink.words(&effect_words(&e.words))?;
    let f = &e.flags;
    let step_4 =
        [f.flag_18d, f.clear_text, f.flare_at_object, f.snap_facing, f.tech_mode, f.game_at_area];
    sink.bytes(&step_4)?;
    sink.byte(f.flag_193)?;
    sink.words(&[e.ai_kind, e.ai_area, e.field_e8])?;
    sink.byte(f.weather)?;
    sink.float(e.ai_fraction)?;
    sink.words(&[e.field_114, e.field_118])?;
    unit_ids(sink, &e.unit_ids)?;
    sink.words(&[e.field_d0, e.ai_object, e.field_ec])?;
    sink.bytes(&[f.flag_189, f.flag_18c])?;
    sink.word(e.id)?;
    sink.bytes(&[f.flag_18a, f.flag_18b])?;
    assert!(sink.at - before >= 4 * 2 + 4 + 4 * 6 + 4 * 37 + 7, "the fixed parts");
    assert!(index(sink.at) <= sink.output.len(), "inside the output");
    Ok(())
}

fn object(sink: &mut Sink<'_>, o: &Object<'_>) -> Result<(), Error> {
    let before = sink.at;
    sink.text(o.name)?;
    unit_ids(sink, &o.unit_ids)?;
    sink.byte(o.frozen)?;
    sink.words(&[o.owner_players, o.type_filter, o.unit_type, o.parent, o.count_min, o.count_max])?;
    sink.byte(o.dynamic)?;
    let tests = [o.area_test, o.proximity_test, o.attribute_test, o.relation_test, o.goal_test];
    sink.words(&tests)?;
    sink.words(&[o.visibility_test, o.area, o.proximity_mode, o.proximity_object, o.attribute])?;
    sink.words(&[o.attribute_low, o.attribute_high, o.field_58, o.goal_type, o.test_players])?;
    sink.byte(o.attribute_flag)?;
    sink.word(o.id)?;
    assert!(sink.at - before >= 4 + 4 + 1 + 4 * 6 + 1 + 4 * 15 + 1 + 4, "the fixed parts");
    assert!(index(sink.at) <= sink.output.len(), "inside the output");
    Ok(())
}

fn area(sink: &mut Sink<'_>, a: &Area<'_>) -> Result<(), Error> {
    let before = sink.at;
    sink.text(a.name)?;
    sink.text(a.description)?;
    for value in [a.anchor_x, a.anchor_y, a.x_min, a.y_min, a.x_max, a.y_max] {
        sink.float(value)?;
    }
    sink.bytes(&[a.flag_68, a.anchor_set])?;
    sink.words(&[a.kind, a.field_60, a.id])?;
    assert!(sink.at - before >= 4 * 2 + 4 * 6 + 2 + 4 * 3, "the fixed parts");
    assert!(index(sink.at) <= sink.output.len(), "inside the output");
    Ok(())
}

fn unit_ids(sink: &mut Sink<'_>, ids: &UnitIds<'_>) -> Result<(), Error> {
    let before = sink.at;
    sink.word(ids.remaining())?;
    sink.bytes(ids.bytes)?;
    assert_eq!(sink.at - before, 4 + 4 * ids.remaining(), "the count and the ids");
    assert!(index(sink.at) <= sink.output.len(), "inside the output");
    Ok(())
}

/// Items 8 to 16 of the note: the counters, the clock, the texts, the camera, no dialog
/// messages, the localization file.
fn tail(sink: &mut Sink<'_>, s: &Summary<'_>) -> Result<(), Error> {
    let before = sink.at;
    sink.words(&s.ids_last)?;
    sink.float(s.clock_ms)?;
    sink.float(s.pass_ms)?;
    s.texts.iter().try_for_each(|text| sink.text(text))?;
    sink.byte(s.camera_panning)?;
    sink.float(s.camera_target_x)?;
    sink.float(s.camera_target_y)?;
    sink.byte(s.flag_236)?;
    // `SaveDialogMessages_005a5d42`: the count, then each message's save (slot 1), which
    // writes what its restore reads.
    sink.word(s.dialog.count())?;
    for message in s.dialog.iter() {
        sink.text(message.text)?;
        sink.word(message.word_30)?;
        sink.text(message.text_18)?;
        sink.words(&[message.word_34, message.word_38, message.word_2c])?;
        sink.byte(message.flag_3c)?;
    }
    sink.text(s.localization)?;
    sink.text(s.localization_2)?;
    assert!(sink.at - before >= 4 * 5 + 4 * 2 + 4 * 7 + 1 + 8 + 1 + 4 + 8, "the fixed parts");
    Ok(())
}
