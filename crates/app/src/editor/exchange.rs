//! The editor's Export and Import (`EESEIAExport::Execute` 00560627, `EESEIAImport::Execute`
//! 00560a0d, `notes/scenario-editor.md` 5.1): the scenario's player-visible texts written to a
//! text file and read back, so that they can be translated.
//!
//! Export writes `{Version_1}` (`DAT_008ac590`) and a blank line, then the scenario manager's
//! texts (`FUN_005b5580`): `{1_After Math}` (text 0, `+0x4`), `{0_Hints}` (text 1, `+0x18`),
//! `{3_Instructions}` (text 5, `+0x68`) and `{2_History}` (text 2, `+0x2c`), each header on its
//! own line and the text after it followed by a blank line; then (`FUN_005a21c8`) every effect
//! with a text, `{id_Effect:name}` and the text (a media effect's replacement text for media
//! kind 1, its message for kinds 2 and 3; an object effect of kind 10 its units' new name); every
//! chat condition (kind 7), `{id_Condition:name}` and the text; and every player after the world
//! in use, `{n_Player Name:name}` with no text **[sure]**.
//!
//! Import (`EEScenarioManager::ImportTriggerText` 005a3899) reads the file line by line: a line
//! the braces split into two pieces starts a section, one in fewer pieces is added to the
//! section's text, one in more is dropped, and a section's text loses the newlines the export put
//! after it. The first line must name a version no newer than 1 (`EESEIAImport::Execute`
//! 00560a0d, string 0x2749). Asked for the first time it checks the whole file
//! (`ValidateScenarioTextTokens_005a506b`): an unknown section, an effect or a condition that
//! does not exist, has another name or is of a kind with no text, and a player not in use each
//! give a line of errors, shown with the question whether to go on (0x2731). With none, or once
//! that question is answered Yes, each section goes where its header says
//! (`EEScenarioManager::ImportText` 005a4845), in the file's order until one cannot: a scenario
//! text by its name (`FUN_005b5650`, case and all), an effect's or a chat condition's text by its
//! id, which also takes the header's name, or a player's name **[sure]**. One import is one step
//! of the history **[port]**.

use super::Editing;
use super::triggers::{Lists, bytes_of, latin};

/// The version Export writes and Import reads at most (`DAT_008ac590`).
const VERSION: u32 = 1;

/// The scenario texts Export writes, in its order: the header's name and the text's slot.
const STORY: [(&str, u32); 4] =
    [("1_After Math", 0), ("0_Hints", 1), ("3_Instructions", 5), ("2_History", 2)];

/// The most bytes an imported file may hold.
const FILE_BYTES_MAX: usize = 1 << 22;

/// The text an effect carries for translation (`FUN_005a21c8`), if its kind has one.
fn effect_text<'a>(effect: &scenario::triggers::Effect<'a>) -> Option<&'a [u8]> {
    let words = &effect.words;
    let text = match (words.category, words.media_kind, words.object_kind) {
        (MEDIA, 1, _) => Some(effect.texts.replacement),
        (MEDIA, 2 | 3, _) => Some(effect.texts.message),
        (OBJECT, _, RENAME) => Some(effect.texts.object_name),
        _ => None,
    };
    assert!(text.is_none_or(|t| t.len() < 1 << 20), "a string of the file");
    assert!(words.category <= 0xff || text.is_none(), "a category");
    text
}

/// The effect categories with a text, an object's and a media one's, and the object effect's kind
/// that renames.
const OBJECT: u32 = 1;
const MEDIA: u32 = 4;
const RENAME: u32 = 10;
/// The chat condition kind, whose text Export writes.
const CHAT: u32 = 7;

impl Editing {
    /// Export's file for the scenario as it stands.
    pub(super) fn export_text(&self) -> String {
        let mut out = format!("{{Version_{VERSION}}}\n\n");
        for (name, slot) in STORY {
            out.push_str(&format!("{{{name}}}\n{}\n\n", self.story(slot)));
        }
        if let Some(lists) = self.triggers.as_deref().and_then(|b| Lists::read(b).ok()) {
            for effect in &lists.effects {
                if let Some(text) = effect_text(effect).filter(|t| !t.is_empty()) {
                    let (id, name) = (effect.id, latin(effect.name));
                    out.push_str(&format!("{{{id}_Effect:{name}}}\n{}\n\n", latin(text)));
                }
            }
            for condition in lists.conditions.iter().filter(|c| c.kind == CHAT) {
                if !condition.chat_text.is_empty() {
                    let (id, name) = (condition.id, latin(condition.name));
                    let text = latin(condition.chat_text);
                    out.push_str(&format!("{{{id}_Condition:{name}}}\n{text}\n\n"));
                }
            }
        }
        for (number, name) in self.player_names() {
            out.push_str(&format!("{{{number}_Player Name:{name}}}\n"));
        }
        assert!(out.starts_with("{Version_"), "the version first");
        assert!(out.len() >= 16, "the header at least");
        out
    }

    /// The players after the world that are in use, with their names.
    fn player_names(&self) -> Vec<(u32, String)> {
        let mut names = Vec::new();
        let summary = scenario::players::read(
            &self.players,
            &mut |p| names.push((p.index, latin(p.name))),
            &mut |_| {},
        );
        let in_use = summary.map_or(0, |s| s.players_in_use);
        names.retain(|(index, _)| *index >= 1 && *index < in_use);
        assert!(names.len() < 1 << 8, "a bounded table");
        assert!(names.iter().all(|(index, _)| *index > 0), "the world is not listed");
        names
    }

    /// Import of `file` (`ImportTriggerText` 005a3899): checked whole first unless `force`, as
    /// the question over a check's errors asks for; the sections applied.
    pub(super) fn import_text(
        &mut self,
        file: &str,
        force: bool,
        string: &dyn Fn(u32) -> String,
    ) -> Result<u32, Refused> {
        if file.len() > FILE_BYTES_MAX {
            return Err(Refused::File(FILE_ERROR));
        }
        let (version, sections) = sections(file)?;
        let chunk = self.triggers.clone().unwrap_or_else(super::triggers::empty_chunk);
        let lists = Lists::read(&chunk).map_err(|_| Refused::File(FILE_ERROR))?;
        let in_use: Vec<u32> = self.player_names().iter().map(|(n, _)| *n).collect();
        if !force {
            let errors = errors((&lists, &in_use), (version, &sections), string);
            if !errors.is_empty() {
                return Err(Refused::Errors(errors));
            }
        }
        let edits = edits((&lists, &in_use), (version, &sections));
        drop(lists);
        let applied = edits.applied;
        self.edit(|editing| editing.apply(&edits));
        assert!(applied as usize <= sections.len(), "a section once");
        assert!(force || applied as usize == sections.len(), "a checked file goes in whole");
        Ok(applied)
    }

    /// The edits of an import, the history left to the caller; whether anything was written.
    fn apply(&mut self, edits: &Edits) -> bool {
        let mut changed = self.apply_records(&edits.effects, &edits.conditions);
        for (number, name) in &edits.players {
            changed |= self.rename(*number, name);
        }
        for (slot, text) in &edits.story {
            changed |= self.write_story(*slot, text);
        }
        assert!(!changed || !self.base.is_empty(), "a scenario written");
        assert!(edits.story.iter().all(|(slot, _)| *slot < 7), "the scenario's texts");
        changed
    }

    /// The effects' and conditions' names and texts set by id in the scenario chunk; whether
    /// it was written.
    fn apply_records(&mut self, effects: &[Named], conditions: &[Named]) -> bool {
        if effects.is_empty() && conditions.is_empty() {
            return false;
        }
        // Every name and text in one buffer, which the edit slices: the lists borrow them.
        let both = || effects.iter().chain(conditions);
        let all: Vec<u8> =
            both().flat_map(|n| [n.name.as_slice(), n.text.as_slice()].concat()).collect();
        let chunk = self.rewritten_triggers(
            |_| all.clone(),
            |lists, typed| {
                let mut at = 0;
                for (slot, named) in both().enumerate() {
                    let (name, rest) = typed[at..].split_at(named.name.len());
                    let text = &rest[..named.text.len()];
                    at += name.len() + text.len();
                    if slot < effects.len() {
                        let Some(effect) = lists.effects.iter_mut().find(|e| e.id == named.id)
                        else {
                            return false;
                        };
                        effect.name = name;
                        match (effect.words.category, effect.words.media_kind) {
                            (MEDIA, 1) => effect.texts.replacement = text,
                            (MEDIA, 2 | 3) => effect.texts.message = text,
                            (OBJECT, _) if effect.words.object_kind == RENAME => {
                                effect.texts.object_name = text;
                            }
                            _ => {}
                        }
                    } else {
                        let found = lists.conditions.iter_mut().find(|c| c.id == named.id);
                        let Some(condition) = found else { return false };
                        (condition.name, condition.chat_text) = (name, text);
                    }
                }
                assert_eq!(at, typed.len(), "every byte given its place");
                true
            },
        );
        let written = chunk.is_some();
        if let Some(chunk) = chunk {
            self.triggers = Some(chunk);
        }
        assert!(!written || self.triggers.is_some(), "rewritten");
        written
    }

    /// The name of the localization file the scenario was exported to (the manager's `+0xac`),
    /// kept in its chunk; empty when it never was.
    pub(super) fn localization(&self) -> String {
        let lists = self.triggers.as_deref().and_then(|b| Lists::read(b).ok());
        let name = lists.map(|l| latin(l.summary.localization)).unwrap_or_default();
        assert!(name.len() < 1 << 20, "a string of the file");
        assert!(self.triggers.is_some() || name.is_empty(), "none without a chunk");
        name
    }

    /// Keeps `name` as the localization file's, as one edit; whether it took.
    pub(super) fn set_localization(&mut self, name: &str) -> bool {
        let chunk = self.rewritten_triggers(
            |_| bytes_of(name),
            |lists, typed| {
                lists.summary.localization = typed;
                true
            },
        );
        let Some(chunk) = chunk else { return false };
        self.checkpoint();
        self.triggers = Some(chunk);
        assert_eq!(self.localization().chars().count(), name.chars().count(), "kept");
        assert!(!self.undo.is_empty(), "undoable");
        true
    }
}

/// The messages an import may end in: a file that cannot be read (0x2728), and a version line
/// missing or too new (0x2749).
pub(super) const FILE_ERROR: u32 = 0x2728;
const BAD_VERSION: u32 = 0x2749;

/// Why an import did not go in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Refused {
    /// The string that says so.
    File(u32),
    /// The check's errors, over which the person is asked whether to go on.
    Errors(Vec<String>),
}

/// A record's id, with the name and the text its section gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Named {
    id: u32,
    name: Vec<u8>,
    text: Vec<u8>,
}

/// What an import writes, and the sections it takes it from.
#[derive(Clone, Debug, Default)]
struct Edits {
    story: Vec<(u32, String)>,
    effects: Vec<Named>,
    conditions: Vec<Named>,
    players: Vec<(u32, String)>,
    applied: u32,
}

/// Where an imported section goes: an id or a number, and the name after the colon.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    Story(u32),
    Effect(u32, String),
    Condition(u32, String),
    Player(u32, String),
    Unknown,
}

/// The whole number a token starts with, as `atoi` reads it: 0 without one.
fn number(text: &str) -> u32 {
    let digits = text.trim_start().trim_start_matches('+');
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
    let value = digits[..end].parse().unwrap_or(0);
    assert!(end <= digits.len(), "a part of the token");
    assert!(end > 0 || value == 0, "no digits, no number");
    value
}

/// A section header's target (`FUN_005b5650`, `ExpandEffectToken_005a446f`,
/// `ExpandConditionToken_005a43eb`, `ExpandPlayerNameToken_005a4546`): a scenario text by name,
/// else `id_Effect:name`, `id_Condition:name` or `number_Player Name:name`, each with something
/// before its word; in version 0 whatever holds an underscore is an effect's.
fn target(key: &str, version: u32) -> Target {
    if let Some((_, slot)) = STORY.iter().find(|(name, _)| key == *name) {
        return Target::Story(*slot);
    }
    let split = |word: &str| {
        let at = key.find(word).filter(|at| *at > 0)?;
        Some((number(&key[..at]), key[at + word.len()..].to_string()))
    };
    let effect = if version == 0 { "_" } else { "_Effect:" };
    let found = if let Some((id, name)) = split(effect) {
        Target::Effect(id, name)
    } else if let Some((id, name)) = split("_Condition:") {
        Target::Condition(id, name)
    } else if let Some((at, name)) = split("_Player Name:") {
        Target::Player(at, name)
    } else {
        Target::Unknown
    };
    assert!(key.len() <= FILE_BYTES_MAX, "from the file");
    assert!(!matches!(found, Target::Story(_)), "the texts are found above");
    found
}

/// `format` with each `%d` and `%s` filled in turn from `values`, as `sprintf` does.
fn filled(format: &str, values: &[&str]) -> String {
    let (mut out, mut rest, mut next) = (String::new(), format, values.iter());
    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        let known = rest[at..].starts_with("%d") || rest[at..].starts_with("%s");
        if known {
            out.push_str(next.next().copied().unwrap_or_default());
        } else {
            out.push('%');
        }
        rest = &rest[at + if known { 2 } else { 1 }..];
    }
    out.push_str(rest);
    assert!(!out.is_empty() || format.is_empty() || !values.is_empty(), "the format's text");
    assert!(values.len() <= 2, "two blanks at most");
    out
}

/// The check's errors (`ValidateScenarioTextTokens_005a506b`), a line for each section that
/// does not fit the scenario: strings 0x272b to 0x272e and 0x2745 to 0x2748.
fn errors(
    (lists, in_use): (&Lists<'_>, &[u32]),
    (version, sections): (u32, &[(String, String)]),
    string: &dyn Fn(u32) -> String,
) -> Vec<String> {
    let mut errors = Vec::new();
    for (key, _) in sections {
        let error = match target(key, version) {
            Target::Story(_) => None,
            Target::Effect(id, name) => match lists.effects.iter().find(|e| e.id == id) {
                None => Some((0x272c, vec![id.to_string(), key.clone()])),
                Some(effect) if effect_text(effect).is_none() => Some((0x272d, vec![key.clone()])),
                Some(effect) if latin(effect.name) != name => {
                    Some((0x272e, vec![key.clone(), latin(effect.name)]))
                }
                Some(_) => None,
            },
            Target::Condition(id, name) => match lists.conditions.iter().find(|c| c.id == id) {
                None => Some((0x2746, vec![id.to_string(), key.clone()])),
                Some(condition) if condition.kind != CHAT => Some((0x2745, vec![key.clone()])),
                Some(condition) if latin(condition.name) != name => {
                    Some((0x2747, vec![key.clone(), latin(condition.name)]))
                }
                Some(_) => None,
            },
            Target::Player(number, _) if in_use.contains(&number) => None,
            Target::Player(number, _) => Some((0x2748, vec![number.to_string()])),
            Target::Unknown => Some((0x272b, vec![key.clone()])),
        };
        if let Some((id, values)) = error {
            let values: Vec<&str> = values.iter().map(String::as_str).collect();
            errors.push(filled(&string(id), &values));
        }
    }
    assert!(errors.len() <= sections.len(), "an error a section at most");
    assert!(sections.len() <= FILE_BYTES_MAX, "sections of the file");
    errors
}

/// What the sections write (`EEScenarioManager::ImportText` 005a4845), in their order until one
/// cannot go in: an unknown section, an effect or a condition that does not exist or has no
/// text. A player not in use is passed over.
fn edits(
    (lists, in_use): (&Lists<'_>, &[u32]),
    (version, sections): (u32, &[(String, String)]),
) -> Edits {
    let mut edits = Edits::default();
    for (key, text) in sections {
        let record = |id: u32, name: &str| Named { id, name: bytes_of(name), text: bytes_of(text) };
        match target(key, version) {
            Target::Story(slot) => edits.story.push((slot, text.clone())),
            Target::Effect(id, name) => {
                let Some(effect) = lists.effects.iter().find(|e| e.id == id) else { break };
                // The name goes in before the kind is looked at, and an effect of a category
                // with no text at all stops nothing.
                edits.effects.push(record(id, &name));
                if effect_text(effect).is_none() && matches!(effect.words.category, OBJECT | MEDIA)
                {
                    break;
                }
            }
            Target::Condition(id, name) => {
                let found = lists.conditions.iter().find(|c| c.id == id);
                if found.is_none_or(|c| c.kind != CHAT) {
                    break;
                }
                edits.conditions.push(record(id, &name));
            }
            Target::Player(number, name) if in_use.contains(&number) => {
                edits.players.push((number, name));
            }
            Target::Player(..) => {}
            Target::Unknown => break,
        }
        edits.applied += 1;
    }
    assert!(edits.applied as usize <= sections.len(), "a section once");
    assert!(edits.story.len() <= sections.len(), "a text a section");
    edits
}

/// The file's version and sections (`EESEIAImport::Execute` 00560a0d, then
/// `ImportTriggerText`'s reading loop): each header line's key with the text of the lines after
/// it, the export's trailing newlines dropped.
fn sections(file: &str) -> Result<(u32, Vec<(String, String)>), Refused> {
    let file = file.replace("\r\n", "\n");
    let mut lines = file.split_inclusive('\n');
    let first = lines.next().unwrap_or_default();
    let version = first
        .split_once("{Version_")
        .and_then(|(_, rest)| rest.split_once('}'))
        .map(|(version, _)| number(version))
        .ok_or(Refused::File(BAD_VERSION))?;
    if version > VERSION {
        return Err(Refused::File(BAD_VERSION));
    }
    let mut sections: Vec<(String, String)> = Vec::new();
    for line in lines {
        let pieces: Vec<&str> = line.split(['{', '}']).filter(|p| !p.is_empty()).collect();
        if pieces.len() == 2 {
            sections.push((pieces[0].to_string(), String::new()));
        } else if let Some((_, text)) = sections.last_mut().filter(|_| pieces.len() < 2) {
            text.push_str(line);
        }
    }
    // Each section's text loses the two newlines Export wrote after it.
    for (_, text) in &mut sections {
        for _ in 0..2 {
            if text.ends_with('\n') {
                text.pop();
            }
        }
    }
    assert!(sections.len() <= file.len(), "a section a line at most");
    assert!(version <= VERSION, "a version read");
    Ok((version, sections))
}

#[cfg(test)]
mod tests {
    use super::super::tests::waterloo;

    /// The strings the check fills, as the original's say them.
    fn string(id: u32) -> String {
        let text = match id {
            0x272b => "{%s} is an invalid token",
            0x272c => "(%d) is an invalid effect id for token {%s}",
            0x2748 => "Invalid Player Number(%d) for this Scenario.",
            _ => "%s",
        };
        text.to_owned()
    }

    /// The file is read as the export wrote it: sections by their headers, texts without the
    /// trailing newlines, a line of more pieces dropped, a newer version refused.
    #[test]
    fn sections_read_as_written() {
        let file = "{Version_1}\n\n{0_Hints}\nline one\na{b}c\nline two\n\n{2_Player Name:Ney}\n";
        let (version, read) = super::sections(file).unwrap();
        assert_eq!(version, 1);
        assert_eq!(read[0], ("0_Hints".to_string(), "line one\nline two".to_string()));
        assert_eq!(read[1], ("2_Player Name:Ney".to_string(), String::new()));
        let newer = super::sections("{Version_2}\n");
        assert_eq!(newer, Err(super::Refused::File(0x2749)), "a newer version");
        let effect = super::Target::Effect(7, "<Trigger 3>".to_owned());
        assert_eq!(super::target("7_Effect:<Trigger 3>", 1), effect);
        assert_eq!(super::target("0_hints", 1), super::Target::Unknown, "the case counts");
        assert_eq!(super::target("_Effect:x", 1), super::Target::Unknown, "no number before it");
        assert_eq!(super::target("7_x", 0), super::Target::Effect(7, "x".to_owned()));
    }

    /// With the user's data, Waterloo's export imported into a fresh copy after its hints and a
    /// player's name were changed in the file sets those back as one step of the history:
    /// export, import and export again give the edited file. A file with an unknown effect, an
    /// unknown section and a player not in use is refused with a line for each, changing
    /// nothing; forced, what comes before the first that cannot go in does.
    #[test]
    fn an_export_imports_back() {
        let Some((mut editing, copy)) = waterloo("exchange") else { return };
        let exported = editing.export_text();
        assert!(exported.starts_with("{Version_1}\n\n{1_After Math}\n"), "the header");
        let edited = exported.replacen("{0_Hints}\n", "{0_Hints}\nTranslated hint.\n", 1);
        let first = editing.player_names()[0].clone();
        let renamed = edited.replacen(
            &format!("{{{}_Player Name:{}}}", first.0, first.1),
            &format!("{{{}_Player Name:Napoleon}}", first.0),
            1,
        );
        let steps = editing.undo.len();
        editing.import_text(&renamed, false, &string).unwrap();
        assert_eq!(editing.undo.len(), steps + 1, "one step");
        assert!(editing.story(1).starts_with("Translated hint."), "the hints imported");
        assert_eq!(editing.player_names()[0].1, "Napoleon", "the name imported");
        assert_eq!(editing.export_text(), renamed, "the import exports as the file");
        let before = editing.export_text();
        let bad = "{Version_1}\n\n{2_History}\nNew.\n\n{99_Player Name:x}\n\
                   {999999_Effect:none}\nx\n\n{0_Hints}\nnot reached\n\n{odd}\n";
        let refused = editing.import_text(bad, false, &string);
        let errors = vec![
            "Invalid Player Number(99) for this Scenario.".to_owned(),
            "(999999) is an invalid effect id for token {999999_Effect:none}".to_owned(),
            "{odd} is an invalid token".to_owned(),
        ];
        assert_eq!(refused, Err(super::Refused::Errors(errors)));
        assert_eq!(editing.export_text(), before, "nothing changed");
        assert_eq!(editing.import_text(bad, true, &string), Ok(2), "up to the unknown effect");
        assert_eq!(editing.story(2), "New.", "the history imported");
        assert!(editing.story(1).starts_with("Translated hint."), "the hints after it not");
        assert!(editing.set_localization("Waterloo.lcl"), "the file's name kept");
        assert_eq!(editing.localization(), "Waterloo.lcl");
        let _ = std::fs::remove_file(copy);
    }
}
