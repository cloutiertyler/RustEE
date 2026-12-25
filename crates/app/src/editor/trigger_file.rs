//! The editor's triggers-only save and load (`EEUIESaveScenarioTriggersOnly::ProcessEvent`
//! 0058ca8c, `EEUIELoadScenarioTriggersOnly::ProcessEvent` 0058d34e) and its quick save and load
//! (`EEAQuickSaveLoad::Execute` 005952d3), `notes/scenario-editor.md` 5.2.
//!
//! **Triggers only [sure for the code].** The save opens `ScenarioTriggers.scn` in the game's
//! folder and writes the scenario manager into it alone (its slot 3, `Save`), then writes a
//! report, `ScenarioTriggers.txt`: for each trigger its name, `Description:` and the text in
//! quotes when it has one, `\tTrigger starts OFF` when it is not active, `\tConditions True for
//! %d` when it holds, `\tLooping` when it loops, then `\tIf ` with each condition reference
//! (` NOT` when negated, ` (name) ` or ` (BAD CONDITION) `, ` AND` or ` OR` by its link) and
//! `\n\tThen ` with each effect reference (` (Delay %d sec) ` when delayed, ` (name) ` or ` (BAD
//! EFFECT) `, the link), and a blank line; then every effect after the built-in with a category
//! that no trigger calls, every condition of kind 2 or more no trigger tests, every object no
//! condition, effect or other object names and every area after the two built-in no effect or
//! object names, one line each; then a warning for each looping trigger that calls an effect
//! renaming objects or changing a class attribute (category 1, kinds 10 and 12) or a player's
//! tech (category 2, kind 5). The load reads `ScenarioTriggers.scn` back into the manager (slot
//! 1, `Load`). The port writes the file as a scenario file holding the scenario chunk alone,
//! beside the scenario rather than in the game's folder **[port]**.
//!
//! **Quick save [sure for the code].** `EEAQuickSaveLoad` saves the whole game into a memory
//! archive (`+0x24`) under the name `EEQuickSave`, and writes it to a file when `+0x29` is set
//! (`QuickSaveWriteFile_0059554b`); with `+0x28` set it loads the game back from it. The port keeps
//! the editor's state in memory and writes the scenario as `EEQuickSave.scn` beside it; a quick
//! load is itself undoable **[port]**.

use super::Editing;
use super::triggers::{Lists, Pool, latin};
use scenario::triggers::{BUILT_IN_AREAS, LINK_AND, LINK_OR};
use std::fmt::Write as _;

const _: () = assert!(BUILT_IN_AREAS == 2, "the areas start after two");

/// The triggers-only file and its report, beside the scenario.
pub(super) const TRIGGERS_FILE: &str = "ScenarioTriggers.scn";
pub(super) const REPORT_FILE: &str = "ScenarioTriggers.txt";
/// The quick save's file.
pub(super) const QUICK_FILE: &str = "EEQuickSave.scn";

/// A link's word in the report.
fn link(link: u32) -> &'static str {
    let word = match link {
        LINK_AND => " AND",
        LINK_OR => " OR",
        _ => "",
    };
    assert!(word.len() <= 4, "a short word");
    assert!(link != LINK_AND || word == " AND", "and");
    word
}

/// `ScenarioTriggers.txt` for the scenario chunk `lists`.
pub(super) fn report(lists: &Lists<'_>) -> String {
    let mut out = String::new();
    for (at, trigger) in lists.triggers.iter().enumerate() {
        let _ = writeln!(out, "{}", latin(trigger.name));
        if !trigger.description.is_empty() {
            let _ = writeln!(out, "Description:\n\"{}\"", latin(trigger.description));
        }
        if trigger.active == 0 {
            out.push_str("\tTrigger starts OFF\n");
        }
        if trigger.hold_seconds != 0 {
            let _ = writeln!(out, "\tConditions True for {}", trigger.hold_seconds);
        }
        if trigger.looping != 0 {
            out.push_str("\tLooping\n");
        }
        out.push_str("\tIf ");
        for reference in &lists.ifs[at] {
            if reference.not != 0 {
                out.push_str(" NOT");
            }
            out.push_str(&record_name(lists, Pool::Condition, reference.condition, "CONDITION"));
            out.push_str(link(reference.link));
        }
        out.push_str("\n\tThen ");
        for reference in &lists.thens[at] {
            if reference.delay_seconds != 0 {
                let _ = write!(out, " (Delay {} sec) ", reference.delay_seconds);
            }
            out.push_str(&record_name(lists, Pool::Effect, reference.effect, "EFFECT"));
            out.push_str(link(reference.link));
        }
        out.push_str("\n\n");
    }
    unused(lists, &mut out);
    warnings(lists, &mut out);
    assert!(out.len() >= lists.triggers.len() * 10, "a few lines a trigger");
    assert!(lists.ifs.len() == lists.triggers.len(), "references for each");
    out
}

/// ` (name) ` of record `index` of `pool`, or ` (BAD KIND) ` past the pool's end.
fn record_name(lists: &Lists<'_>, pool: Pool, index: u32, kind: &str) -> String {
    let end = lists.count(pool) + pool.built_in();
    let named = if index < end {
        format!(" ({}) ", lists.name(pool, index))
    } else {
        format!(" (BAD {kind}) ")
    };
    assert!(named.starts_with(" ("), "in brackets");
    assert!(named.ends_with(") "), "in brackets");
    named
}

/// The report's lines for the records nothing uses.
fn unused(lists: &Lists<'_>, out: &mut String) {
    let built = |pool: Pool| pool.built_in();
    let called = |index: u32| lists.thens.iter().flatten().any(|r| r.effect == index);
    for (at, effect) in lists.effects.iter().enumerate() {
        let index = u32::try_from(at).expect("bounded") + built(Pool::Effect);
        if effect.words.category != 0 && !called(index) {
            let _ = writeln!(out, "Effect: ({}) is not used in any trigger", latin(effect.name));
        }
    }
    let tested = |index: u32| lists.ifs.iter().flatten().any(|r| r.condition == index);
    for (at, condition) in lists.conditions.iter().enumerate() {
        let index = u32::try_from(at).expect("bounded") + built(Pool::Condition);
        if condition.kind >= 2 && !tested(index) {
            let name = latin(condition.name);
            let _ = writeln!(out, "Condition: ({name}) is not used in any trigger");
        }
    }
    for (at, object) in lists.objects.iter().enumerate() {
        let index = u32::try_from(at).expect("bounded") + built(Pool::Object);
        let by_effect = lists.effects.iter().any(|e| {
            let w = &e.words;
            // `+0x144`, a media effect's text slot, is compared with them in the original too.
            let named = [w.object, w.toward_object, w.game_object, w.place_object, w.text_slot];
            named.contains(&index) || e.ai_object == index || e.unit_ids.clone().any(|o| o == index)
        });
        // An object condition counts only when some trigger tests it.
        let by_condition = lists.conditions.iter().enumerate().any(|(c, condition)| {
            let tested_here = tested(u32::try_from(c).expect("bounded") + built(Pool::Condition));
            condition.kind == 1 && condition.object == index && tested_here
        });
        let by_object =
            lists.objects.iter().any(|o| o.parent == index || o.proximity_object == index);
        if !by_effect && !by_condition && !by_object {
            let name = latin(object.name);
            let _ = writeln!(
                out,
                "Object: ({name}) is not used in any condition, effect or other object"
            );
        }
    }
    for (at, area) in lists.areas.iter().enumerate() {
        let index = u32::try_from(at).expect("bounded") + BUILT_IN_AREAS;
        let used = lists.effects.iter().any(|e| {
            [e.words.area, e.words.to_area, e.words.game_area, e.ai_area].contains(&index)
        }) || lists.objects.iter().any(|o| o.area == index);
        if !used {
            let name = latin(area.name);
            let _ = writeln!(out, "Area: ({name}) is not used in any condition, effect or Object");
        }
    }
    assert!(lists.effects.len() <= scenario::triggers::RECORD_COUNT_MAX as usize, "bounded");
}

/// The performance warnings for looping triggers.
fn warnings(lists: &Lists<'_>, out: &mut String) {
    for (at, trigger) in lists.triggers.iter().enumerate() {
        if trigger.looping == 0 {
            continue;
        }
        for reference in &lists.thens[at] {
            let Some(at) = reference.effect.checked_sub(Pool::Effect.built_in()) else { continue };
            let Some(effect) = lists.effects.get(at as usize) else { continue };
            let w = &effect.words;
            let heavy = (w.category == 1 && matches!(w.object_kind, 10 | 12))
                || (w.category == 2 && w.player_kind == 5);
            if heavy {
                let _ = writeln!(
                    out,
                    "WARNING: Potential performance issue with looping Trigger ({}) calling \
                     effect ({}) which repeatedly sets the objects name, class attribute or \
                     player tech",
                    latin(trigger.name),
                    latin(effect.name)
                );
            }
        }
    }
    assert!(lists.thens.len() == lists.triggers.len(), "references for each");
    assert!(!out.contains("WARNING") || lists.triggers.iter().any(|t| t.looping != 0));
}

impl Editing {
    /// Writes the scenario chunk alone (`directory/ScenarioTriggers.scn`) and its report
    /// (`ScenarioTriggers.txt`); the file written.
    pub(super) fn save_triggers_only(
        &self,
        directory: &std::path::Path,
    ) -> Result<std::path::PathBuf, String> {
        let body = self.triggers.clone().unwrap_or_else(super::triggers::empty_chunk);
        let lists = Lists::read(&body)?;
        let report = report(&lists);
        let parsed = scenario::Scenario::parse(&self.base).map_err(|e| format!("{e:?}"))?;
        let (major, minor) = (scenario::triggers::FORMAT_MAJOR, scenario::triggers::FORMAT_MINOR);
        let chunk =
            scenario::Chunk { major, minor, kind: scenario::ChunkKind::Scenario, body: &body };
        let mut written = vec![0u8; (parsed.header_bytes.len() + body.len()) * 2 + 4096];
        let length = scenario::write_packed(parsed.header_bytes, &[chunk], &mut written)
            .map_err(|e| format!("writing: {e:?}"))?;
        let target = directory.join(TRIGGERS_FILE);
        std::fs::write(&target, &written[..length as usize]).map_err(|e| format!("{e}"))?;
        std::fs::write(directory.join(REPORT_FILE), report).map_err(|e| format!("{e}"))?;
        assert!(length > 0, "a file");
        assert!(!body.is_empty(), "a chunk");
        Ok(target)
    }

    /// Reads `directory/ScenarioTriggers.scn` back as the scenario's triggers, as one edit.
    pub(super) fn load_triggers_only(&mut self, directory: &std::path::Path) -> Result<(), String> {
        let bytes = std::fs::read(directory.join(TRIGGERS_FILE)).map_err(|e| format!("{e}"))?;
        let (chunk, locked) = super::trigger_chunk(&bytes);
        let chunk =
            chunk.ok_or(if locked { "triggers of another version" } else { "no triggers" })?;
        self.checkpoint();
        (self.triggers, self.triggers_locked) = (Some(chunk), false);
        assert!(self.triggers.is_some(), "loaded");
        assert!(!self.triggers_locked, "editable");
        Ok(())
    }

    /// The quick save: the state kept for a quick load, and the scenario written to
    /// `directory/EEQuickSave.scn`.
    pub(super) fn quick_save(&mut self, directory: &std::path::Path) -> Result<String, String> {
        self.quick = Some(self.snapshot(self.undo.last()));
        let target = directory.join(QUICK_FILE);
        let target = target.to_str().ok_or("a path")?;
        let written = super::save_to(self, target)?;
        assert!(self.quick.is_some(), "kept");
        assert!(!written.is_empty(), "a file");
        Ok(written)
    }

    /// The quick load: the state the last quick save kept, as one edit; whether there was one.
    pub(super) fn quick_load(&mut self) -> bool {
        let Some(state) = self.quick.clone() else { return false };
        self.checkpoint();
        self.restore(state);
        assert!(self.quick.is_some(), "kept for another load");
        assert!(!self.undo.is_empty(), "undoable");
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::waterloo;

    /// With the user's data, Waterloo's triggers saved alone and loaded into a copy whose
    /// triggers were replaced by an empty chunk come back byte for byte, and the report names
    /// every trigger, each with its If and Then lines.
    #[test]
    fn triggers_saved_alone_load_back() {
        let Some((mut editing, copy)) = waterloo("triggers-only") else { return };
        let directory = std::env::temp_dir().join(format!("ee-triggers-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let before = editing.triggers.clone().expect("Waterloo has triggers");
        editing.save_triggers_only(&directory).unwrap();
        editing.triggers = Some(super::super::triggers::empty_chunk());
        editing.load_triggers_only(&directory).unwrap();
        assert_eq!(editing.triggers.as_ref(), Some(&before), "the same chunk");
        let report = std::fs::read_to_string(directory.join(super::REPORT_FILE)).unwrap();
        let lists = super::Lists::read(&before).unwrap();
        for trigger in &lists.triggers {
            assert!(report.contains(&super::latin(trigger.name)), "each trigger named");
        }
        assert_eq!(report.matches("\tIf ").count(), lists.triggers.len(), "an If each");
        assert_eq!(report.matches("\n\tThen ").count(), lists.triggers.len(), "a Then each");
        let _ = std::fs::remove_dir_all(directory);
        let _ = std::fs::remove_file(copy);
    }

    /// A quick save kept in memory comes back with a quick load after a later edit, and the
    /// load is itself undone by undo.
    #[test]
    fn a_quick_load_restores_the_quick_save() {
        let Some((mut editing, copy)) = waterloo("quick") else { return };
        let directory = std::env::temp_dir().join(format!("ee-quick-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        assert!(!editing.quick_load(), "nothing saved yet");
        editing.quick_save(&directory).unwrap();
        let saved = editing.players.clone();
        let first = editing.ids[0];
        editing.checkpoint();
        editing.delete(&[first]);
        assert_ne!(editing.players, saved, "an edit after the save");
        let edited = editing.players.clone();
        assert!(editing.quick_load(), "a quick save to load");
        assert_eq!(editing.players, saved, "the quick save's state");
        assert!(editing.step_back(), "undo");
        assert_eq!(editing.players, edited, "the load undone");
        assert!(directory.join(super::QUICK_FILE).exists(), "the file written");
        let _ = std::fs::remove_dir_all(directory);
        let _ = std::fs::remove_file(copy);
    }
}
