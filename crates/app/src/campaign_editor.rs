//! The campaign editor (`EECampaignEditorBehavior`, `EECampaign`; `notes/scenario-editor.md`
//! 7): a campaign being made, its tags and its scenarios in order, and the archive it saves to
//! `data\Campaigns\<name>.ssa`, read back by the campaign screen (`crate::campaigns`).
//!
//! - `Draft::new`: `EECampaignEditorBehavior::New` (0067446a), the four default texts.
//! - `Draft::add`, `remove`, `move_by`: `AddScenario` (00674264), `RemoveScenario` (00674fe3),
//!   `MoveScenario` (00674319), each marking the draft changed (`+0xe9`).
//! - `Draft::validate`: `Validate` (0067525a): a name, then at least one scenario.
//! - `Draft::archive`: `EECampaign::Save` (00673ec6) and `SaveArchive` (00673ca2): the tags,
//!   the scenario list (`FUN_00672cf6`), each scenario (`ListScenarioFiles` 00673391), each
//!   sound the scenarios' media effects play (`ListEffectSounds` 00673ba4, `ListEffectSound`
//!   00673845), the briefing sound and map picture each scenario names
//!   (`EESMMediaStrings::ListMediaFiles` 005b4fd5), and the background picture. A file found
//!   nowhere refuses the save; one inside the game's own archive is left out
//!   (`EECampaign::NotArchived` 00673c6e).
//! - `Draft::unlocked`, `enter_password`: `GetIsUnlocked` (00674737) and `SetPassword` (006751d0);
//!   the password is saved encrypted (`scenario::campaign_password`).
//! - `Draft::load`: `EECampaignEditorBehavior::Load` (00675108), through the campaign reader.

use std::path::{Path, PathBuf};

/// The game's data folder under the user's files, which holds `Scenarios`, `Sounds` and
/// `Campaigns`.
const DATA: &str = "game/installed/Empire Earth/Data";

/// Where a campaign's files come from: `Scenarios\` and `Sounds\` of the game's data, and the
/// archive whose files every install has.
#[derive(Clone, Debug)]
pub struct Folders {
    pub scenarios: PathBuf,
    pub sounds: PathBuf,
    pub archive: PathBuf,
}

impl Folders {
    /// The game's own folders under the user's files at `root`.
    pub fn of(root: &Path) -> Folders {
        let data = root.join(DATA);
        Folders {
            scenarios: data.join("Scenarios"),
            sounds: data.join("Sounds"),
            archive: data.join("data.ssa"),
        }
    }
}
/// The default texts of a new campaign (`New` 0067446a): its name, e-mail, author and
/// description (strings 0x1bd1 to 0x1bd4, set at `+0x60`, `+0x10`, `+0x24` and `+0x4c`, which
/// `OpenCampaignArchive_00672f9f` reads from the tags of those names).
const NEW_STRINGS: [u32; 4] = [0x1bd1, 0x1bd2, 0x1bd3, 0x1bd4];
/// The refusals `Validate` raises: no name (0x1bd0), no scenario (0x1bca).
pub const NO_NAME: u32 = 0x1bd0;
pub const NO_SCENARIO: u32 = 0x1bca;
/// The civilization a campaign requires when none is chosen (`DAT_008a4d8c`, one space).
const NO_CIVILIZATION: &str = " ";
/// The media effects whose sound a campaign carries: category 4, kinds 0 (Sound) and 2
/// (Message) (`ListEffectSound` tests `+0x100` and `+0xf0`).
const MEDIA: u32 = 4;
/// The sound extensions tried for a name without one (`DAT_008aa3e0`, `DAT_008aa3d8`).
const SOUND_EXTENSIONS: [&str; 2] = [".wav", ".mp3"];
/// The extension of a briefing's map picture (`DAT_008ac70c`).
const PICTURE_EXTENSIONS: [&str; 1] = [".jpg"];
/// What a text or the background holds when nothing is chosen (string 0x4e29).
pub const NONE: &str = "<NONE>";
/// The refusal naming the files a scenario uses that were found nowhere (string 0x1bd6).
const FILES_MISSING: u32 = 0x1bd6;
/// "The campaign %s has a scenario %s which differs from the version in your Scenario folder":
/// said of a scenario whose loose copy differs, and of one a save cannot read.
pub const DIFFERS: u32 = 0x7c67;
/// "The campaign couldn't be deleted. Is it open in another program?"
pub const NOT_DELETED: u32 = 0x1bd7;
/// The campaign loader's refusals (`OpenCampaignArchive_00672f9f`): the file does not open, a
/// required tag or the list is missing, a listed scenario is not in the game's folders.
pub const NOT_OPENED: u32 = 0x1bf0;
pub const TAG_UNREAD: u32 = 0x1bfc;
pub const NOT_ON_DISK: u32 = 0x1bfb;
/// A save's: the scenario list cannot be made in the campaigns' folder
/// (`SaveCampaignScenarioList_00672cf6`), the archive cannot be written (`SaveArchive`).
const LIST_UNWRITTEN: u32 = 0x1bd5;
const NOT_WRITTEN: u32 = 0x1bcb;
/// The most bytes an archive the editor writes may take.
const ARCHIVE_BYTES_MAX: usize = 256 << 20;

/// The archive's two directories.
const SCENARIOS: &str = "scenarios\\";
const SOUNDS: &str = "sounds\\";

/// A file a scenario names: what names it, its directory, its name, and the extensions tried when the name has
/// none of them.
type NamedFile = (Names, &'static str, String, &'static [&'static str]);

/// What names a file: the scenario's briefing, or one of its effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Names {
    Briefing,
    Effect,
}

/// The line a file found nowhere adds to the refusal 0x1bd6: a briefing's is its name alone,
/// up to its extension (`EESMMediaStrings::GetMediaFile_005b507a` splits the path and shows its
/// middle part); an effect's sound is the path the effect gives (`ListEffectSound` 00673845).
fn missing_line(names: Names, name: &str) -> String {
    let line = match names {
        Names::Briefing => format!("{}\n", name.split('.').next().unwrap_or(name)),
        Names::Effect => format!("Sounds\\{name}\n"),
    };
    assert!(line.ends_with('\n'), "a line");
    assert!(line.len() <= name.len() + 8, "the name and its folder");
    line
}

/// An archive file: its entry name and its bytes.
pub type Named = (Vec<u8>, Vec<u8>);

/// Why the editor refuses: a language string, the words its `%s` take in turn, and the text
/// after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub string: u32,
    pub words: Vec<String>,
    pub after: String,
}

impl Refusal {
    /// The refusal that is string `id` alone.
    pub fn plain(id: u32) -> Refusal {
        Refusal::with(id, Vec::new())
    }

    /// String `id` with `words` in its `%s`.
    pub fn with(string: u32, words: Vec<String>) -> Refusal {
        assert!(string < 1 << 16, "a string id");
        assert!(words.len() <= 2, "at most the campaign and the scenario");
        Refusal { string, words, after: String::new() }
    }

    /// What the message box says, `string` giving the language's strings.
    pub fn text(&self, string: &dyn Fn(u32) -> String) -> String {
        let filled = self.words.iter().fold(string(self.string), |t, w| t.replacen("%s", w, 1));
        let text = format!("{filled}{}", self.after);
        assert!(text.ends_with(&self.after), "the text after last");
        text
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        assert!(self.string != 0, "a string");
        assert!(self.words.len() <= 2, "two words at most");
        write!(out, "string {:#x} {:?}{}", self.string, self.words, self.after)
    }
}

/// A campaign being edited.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub name: String,
    pub description: String,
    pub author: String,
    pub email: String,
    pub civilization: String,
    /// The background picture, a file of the scenarios' folder; empty for none.
    pub background: String,
    /// The scenarios' stems (the list's names less `.scn`), in the order they are played.
    pub scenarios: Vec<String>,
    /// Changed since it was saved or loaded (`+0xe9`).
    pub changed: bool,
    /// Made by New and not yet saved (`+0xe8`), which unlocks it (`GetIsUnlocked` 00674737).
    pub new: bool,
    /// The campaign's password (`EECampaign +0x88`), as typed; empty for none. The file keeps it
    /// encrypted (`campaign_password`).
    pub password: String,
    /// The password the person has entered (`EECampaignEditorBehavior +0xd4`, `SetPassword`
    /// 006751d0), which unlocks a campaign that has one and is the password a save writes.
    pub entered: String,
}

impl Draft {
    /// `New` (0067446a): the four texts from the language strings, no scenarios, unchanged.
    pub fn new(string: &dyn Fn(u32) -> String) -> Draft {
        let [name, email, author, description] = NEW_STRINGS.map(string);
        let draft = Draft {
            name,
            description,
            author,
            email,
            civilization: NO_CIVILIZATION.to_owned(),
            background: String::new(),
            scenarios: Vec::new(),
            changed: false,
            new: true,
            password: String::new(),
            entered: String::new(),
        };
        assert!(draft.scenarios.is_empty(), "no scenarios yet");
        assert!(draft.password.is_empty(), "the password empty");
        assert!(!draft.changed && draft.new, "new and unchanged");
        draft
    }

    /// `GetIsUnlocked` (00674737): a new campaign, one without a password, or one whose
    /// password was entered.
    pub fn unlocked(&self) -> bool {
        let unlocked = self.new || self.password.is_empty() || self.entered == self.password;
        assert!(!self.new || unlocked, "a new campaign is unlocked");
        unlocked
    }

    /// `SetPassword` (006751d0): the password entered, which marks the campaign changed.
    pub fn enter_password(&mut self, text: &str) {
        self.entered = text.to_owned();
        self.changed = true;
        assert!(self.changed && self.entered == text, "entered");
    }

    /// `AddScenario` (00674264): `stem` goes at the end unless the list holds it; whether it
    /// was added.
    pub fn add(&mut self, stem: &str) -> bool {
        if stem.is_empty() || self.scenarios.iter().any(|s| s == stem) {
            return false;
        }
        self.scenarios.push(stem.to_owned());
        self.changed = true;
        assert!(self.scenarios.last().is_some_and(|s| s == stem), "at the end");
        assert!(self.scenarios.len() <= scenario::campaign::SCENARIO_COUNT_MAX as usize);
        true
    }

    /// `RemoveScenario` (00674fe3): `stem` taken out; whether it was there.
    pub fn remove(&mut self, stem: &str) -> bool {
        let Some(at) = self.scenarios.iter().position(|s| s == stem) else { return false };
        self.scenarios.remove(at);
        self.changed = true;
        assert!(!self.scenarios.iter().any(|s| s == stem), "gone");
        true
    }

    /// `MoveScenario` (00674319): `stem` moved `by` places (−1 up, 1 down). The target is its
    /// place plus `by`, refused off the list; the stem is taken out and put back at the target,
    /// one less when the target lies more than one past it (so a move of two goes one).
    pub fn move_by(&mut self, stem: &str, by: i32) -> bool {
        let Some(at) = self.scenarios.iter().position(|s| s == stem) else { return false };
        let place = i64::try_from(at).expect("a short list") + 1;
        let mut target = place - 1 + i64::from(by);
        let count = i64::try_from(self.scenarios.len()).expect("a short list");
        if target < 0 || target >= count {
            return false;
        }
        let moved = self.scenarios.remove(at);
        if place < target {
            target -= 1;
        }
        self.scenarios.insert(usize::try_from(target).expect("in range"), moved);
        self.changed = true;
        assert!(self.scenarios.iter().any(|s| s == stem), "still listed");
        assert_eq!(i64::try_from(self.scenarios.len()), Ok(count), "moved, none lost");
        true
    }

    /// `Validate` (0067525a): a name (`ValidateName` 00675202), then a scenario
    /// (`ValidateScenarios` 00675291); the refusal's string otherwise.
    pub fn validate(&self) -> Result<(), u32> {
        if self.name.is_empty() {
            return Err(NO_NAME);
        }
        if self.scenarios.is_empty() {
            return Err(NO_SCENARIO);
        }
        assert!(!self.name.is_empty(), "named");
        Ok(())
    }

    /// The archive's files, sorted by name as the engine's directory keeps them: the scenario
    /// list, each scenario and the background picture under `scenarios\`, and each sound its
    /// scenarios' media effects play under `sounds\`, every name lower case after the prefix.
    pub fn files(&self, folders: &Folders) -> Result<Vec<Named>, Refusal> {
        // A scenario that does not read takes the string of one that differs (006737e1).
        let unread = |name: &str| {
            Refusal::with(DIFFERS, vec![self.name.clone(), format!("Scenarios\\{name}")])
        };
        let mut files = std::collections::BTreeMap::new();
        let names: Vec<String> = self.scenarios.iter().map(|s| format!("{s}.scn")).collect();
        let listed: Vec<&[u8]> = names.iter().map(String::as_bytes).collect();
        let mut list = vec![0u8; names.iter().map(|n| n.len() + 5).sum()];
        let written = scenario::campaign::write_scenario_names(&listed, &mut list)
            .map_err(|_| Refusal::plain(NOT_WRITTEN))?;
        assert!(written as usize <= list.len(), "the list inside its room");
        list.truncate(written as usize);
        files.insert(scenario::campaign::LIST_ENTRY.to_vec(), list);
        for name in &names {
            let bytes = read(&folders.scenarios.join(name)).map_err(|_| unread(name))?;
            let mut missing = String::new();
            for (at, directory, stem, extensions) in
                named_files(&bytes).map_err(|_| unread(name))?
            {
                let folder = if directory == SOUNDS { &folders.sounds } else { &folders.scenarios };
                if let Some((file, data)) = loose_file(folder, &stem, extensions) {
                    files.insert(entry(directory, &file), data);
                } else if !archived(&folders.archive, directory, &stem, extensions) {
                    missing.push_str(&missing_line(at, &stem));
                }
            }
            if !missing.is_empty() {
                let mut refusal = Refusal::with(FILES_MISSING, vec![format!("Scenarios\\{name}")]);
                refusal.after = format!("\n\n{missing}");
                return Err(refusal);
            }
            files.insert(entry(SCENARIOS, name), bytes);
        }
        if !self.background.is_empty() && self.background != NONE {
            let data = read(&folders.scenarios.join(&self.background))
                .map_err(|_| Refusal::plain(NOT_WRITTEN))?;
            files.insert(entry(SCENARIOS, &self.background), data);
        }
        assert!(files.len() > names.len(), "the list and each scenario");
        assert!(files.contains_key(scenario::campaign::LIST_ENTRY), "the list of scenarios");
        Ok(files.into_iter().collect())
    }

    /// The custom files the campaign would carry besides its scenarios, by their place in the
    /// archive (`ListScenarioFilesDefault_00674827`, which `ShowScenarioList` 005c0eb2 lists):
    /// the pictures and sounds its scenarios name, and the background picture.
    pub fn assets(&self, folders: &Folders) -> Result<Vec<String>, Refusal> {
        let list = scenario::campaign::LIST_ENTRY;
        let prefix = String::from_utf8_lossy(scenario::campaign::PREFIX);
        let own: Vec<Vec<u8>> =
            self.scenarios.iter().map(|s| entry(SCENARIOS, &format!("{s}.scn"))).collect();
        let found: Vec<String> = self
            .files(folders)?
            .into_iter()
            .filter(|(name, _)| name != list && !own.contains(name))
            .map(|(name, _)| String::from_utf8_lossy(&name).replacen(&*prefix, "", 1))
            .collect();
        assert!(found.iter().all(|f| f.contains('\\')), "each under its directory");
        assert!(own.len() == self.scenarios.len(), "its scenarios are another list's");
        Ok(found)
    }

    /// The tags, sorted by key: the password only when one is set, encrypted
    /// (`FUN_00672e9f`, `scenario::campaign_password`) into `password`; the others always, empty
    /// or not, since the loader refuses a campaign without its four texts.
    fn tags<'a>(&'a self, password: &'a [u8]) -> Vec<(&'static [u8], &'a [u8])> {
        // None required is written as the one space a new campaign has (`Save` 00673ec6).
        let none = self.civilization.is_empty();
        let civilization = if none { NO_CIVILIZATION } else { &self.civilization };
        let mut tags: Vec<(&'static [u8], &[u8])> = vec![
            (b"AuthorEmail", self.email.as_bytes()),
            (b"AuthorName", self.author.as_bytes()),
            (b"BackgroundImage", self.background.as_bytes()),
            (b"CampaignDescription", self.description.as_bytes()),
            (b"CampaignName", self.name.as_bytes()),
            (b"CampaignPassword", password),
            (b"RequiredCivName", civilization.as_bytes()),
        ];
        tags.retain(|(key, v)| !v.is_empty() || key != b"CampaignPassword");
        assert!(tags.windows(2).all(|w| w[0].0 < w[1].0), "in key order");
        assert!(tags.len() <= 7, "seven tags at most");
        tags
    }

    /// The archive `EECampaign::Save` writes, once the draft validates.
    pub fn archive(&self, folders: &Folders) -> Result<Vec<u8>, Refusal> {
        self.validate().map_err(Refusal::plain)?;
        let files = self.files(folders)?;
        let mut encrypted = [0u8; scenario::campaign_password::ENCRYPTED_BYTES_MAX as usize];
        let length = scenario::campaign_password::encrypt(self.password.as_bytes(), &mut encrypted)
            .map_err(|_| Refusal::plain(NOT_WRITTEN))?;
        let password: &[u8] =
            if self.password.is_empty() { &[] } else { &encrypted[..length as usize] };
        let listed: Vec<ssa::write::File<'_>> =
            files.iter().map(|(name, data)| ssa::write::File { name, data }).collect();
        let total: usize = files.iter().map(|(n, d)| n.len() + d.len() + 64).sum::<usize>() + 4096;
        let mut out = vec![0u8; total.min(ARCHIVE_BYTES_MAX)];
        let written = ssa::write::write(&listed, &self.tags(password), &mut out)
            .map_err(|_| Refusal::plain(NOT_WRITTEN))?;
        assert!(written as usize <= out.len(), "the archive inside its room");
        out.truncate(written as usize);
        assert!(!out.is_empty(), "an archive has a header");
        Ok(out)
    }

    /// Saves the archive as `Data\Campaigns\<name>.ssa` under the user's files at `root`, the
    /// campaign screen's folder (`crate::campaigns::FOLDER`), and marks the draft saved.
    ///
    /// The original makes the scenario list as a file of the campaigns' folder first (0x1bd5
    /// when it cannot), then the archive (0x1bcb); the port writes the archive alone and tells
    /// the two apart by whether the folder takes a file at all **[port]**. `Save` has no lock
    /// test of its own (the form hides the button): a password box changed on an unlocked
    /// campaign is the new password.
    pub fn save(&mut self, root: &Path) -> Result<PathBuf, Refusal> {
        // `Save` (006750c4): the password entered becomes the campaign's, once it validates.
        self.validate().map_err(Refusal::plain)?;
        self.password.clone_from(&self.entered);
        let bytes = self.archive(&Folders::of(root))?;
        let folder = root.join(crate::campaigns::FOLDER);
        let path = folder.join(format!("{}.ssa", self.name));
        let shut = std::fs::metadata(&folder).map_or(true, |m| m.permissions().readonly());
        std::fs::write(&path, &bytes)
            .map_err(|_| Refusal::plain(if shut { LIST_UNWRITTEN } else { NOT_WRITTEN }))?;
        (self.changed, self.new) = (false, false);
        assert!(!self.changed, "saved");
        Ok(path)
    }

    /// `Load` (00675108): the campaign archive `bytes` read back into a draft, unchanged.
    /// A file that is no archive does not open (0x1bf0); one without its four texts or its list
    /// has a tag unread (0x1bfc).
    pub fn load(bytes: &[u8]) -> Result<Draft, Refusal> {
        let unread = || Refusal::plain(TAG_UNREAD);
        let archive = ssa::Archive::parse(bytes).map_err(|_| Refusal::plain(NOT_OPENED))?;
        let tags = scenario::campaign::Campaign::read(&archive).map_err(|_| unread())?;
        let text = |t: &[u8]| String::from_utf8_lossy(t).into_owned();
        let list = crate::campaigns::entry(&archive, scenario::campaign::LIST_ENTRY)
            .map_err(|_| unread())?;
        let mut scenarios = Vec::new();
        for name in scenario::campaign::scenario_names(&list) {
            let name = text(name.map_err(|_| unread())?);
            scenarios.push(name.strip_suffix(".scn").map_or(name.clone(), str::to_owned));
        }
        let password = match tags.password {
            Some(encrypted) => {
                let mut out = [0u8; scenario::campaign_password::TEXT_BYTES_MAX as usize];
                let length = scenario::campaign_password::decrypt(encrypted, &mut out)
                    .map_err(|_| unread())?;
                text(&out[..length as usize])
            }
            None => String::new(),
        };
        let draft = Draft {
            name: text(tags.name),
            description: text(tags.description),
            author: text(tags.author_name),
            email: text(tags.author_email),
            civilization: tags.required_civilization.map_or(String::new(), text),
            background: tags.background_image.map_or(String::new(), text),
            scenarios,
            changed: false,
            new: false,
            password,
            entered: String::new(),
        };
        assert!(!draft.changed, "as saved");
        Ok(draft)
    }
}

/// `empire-earth --campaign-editor NAME SCENARIO...` (the port's way in until the editor's
/// screen is drawn): opens campaign NAME from the campaigns' folder, or makes a new one (`New`,
/// its name then NAME), edits its list with each argument (a stem of the scenarios' folder) as
/// the editor's Add, Remove and move buttons do, and saves it as Save does. Returns where it was written.
pub fn run(arguments: &[String]) -> Result<String, String> {
    let root = Path::new(".");
    let [_, name, scenarios @ ..] = arguments else {
        return Err("--campaign-editor NAME SCENARIO...".to_owned());
    };
    let path = root.join(crate::campaigns::FOLDER).join(format!("{name}.ssa"));
    let mut draft = match std::fs::read(&path) {
        Ok(bytes) => {
            // The command line knows the password of the campaign it edits.
            let mut draft = Draft::load(&bytes).map_err(|refusal| refusal.to_string())?;
            draft.entered.clone_from(&draft.password);
            draft
        }
        Err(_) => {
            let strings = crate::hud::language_dll(root);
            let string = |id: u32| {
                let mut text = vec![0u16; 256];
                let found =
                    strings.as_deref().and_then(|dll| db::strings::string(dll, id, &mut text).ok());
                found.map_or_else(|| format!("{id:#x}"), |n| String::from_utf16_lossy(&text[..n]))
            };
            let mut draft = Draft::new(&string);
            draft.name.clone_from(name);
            draft
        }
    };
    // Each argument edits the list as the editor's buttons do: `-STEM` removes it, `STEM^` and
    // `STEMv` move it up and down a place, anything else adds it.
    for argument in scenarios {
        let stem = |s: &str| s.strip_suffix(".scn").unwrap_or(s).to_owned();
        if let Some(rest) = argument.strip_prefix('-') {
            draft.remove(&stem(rest));
        } else if let Some(rest) = argument.strip_suffix('^') {
            draft.move_by(&stem(rest), -1);
        } else if let Some(rest) = argument.strip_suffix('v') {
            draft.move_by(&stem(rest), 1);
        } else {
            draft.add(&stem(argument));
        }
    }
    let written = draft.save(root).map_err(|refusal| refusal.to_string())?;
    assert!(!draft.changed, "saved");
    Ok(format!(
        "campaign {} with {} scenarios: {}",
        draft.name,
        draft.scenarios.len(),
        written.display()
    ))
}

/// An archive entry's name: the directory, the prefix, the file's name in lower case.
fn entry(directory: &str, name: &str) -> Vec<u8> {
    let prefix = String::from_utf8_lossy(scenario::campaign::PREFIX);
    let entry = format!("{directory}{prefix}{}", name.to_lowercase()).into_bytes();
    assert!(entry.len() > directory.len(), "a name");
    entry
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The sounds the scenario file `bytes` plays through its media effects (`ListEffectSound`:
/// category 4, kind 0 or 2, a sound named), each once.
fn effect_sounds(bytes: &[u8]) -> Result<Vec<String>, String> {
    let parsed = scenario::Scenario::parse(bytes).map_err(|e| format!("scenario: {e:?}"))?;
    let found = parsed.chunks().flatten().find(|c| c.kind == scenario::ChunkKind::Scenario);
    let Some(chunk) = found else { return Ok(Vec::new()) };
    let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
    chunk.read_into(&mut body).map_err(|e| format!("triggers: {e:?}"))?;
    let mut sounds = Vec::new();
    let mut found = |record: scenario::triggers::Record<'_>| {
        if let scenario::triggers::Record::Effect(effect) = record {
            let w = effect.words;
            if w.category == MEDIA
                && matches!(w.media_kind, 0 | 2)
                && !effect.texts.sound.is_empty()
            {
                let sound = String::from_utf8_lossy(effect.texts.sound).into_owned();
                if !sounds.contains(&sound) {
                    sounds.push(sound);
                }
            }
        }
    };
    let read = scenario::triggers::read(&body, chunk.major, chunk.minor, &mut found);
    read.map_err(|e| format!("triggers: {e:?}"))?;
    assert!(sounds.iter().all(|s| !s.is_empty()), "named sounds");
    Ok(sounds)
}

/// The files the scenario `bytes` names besides itself: the briefing's sound (text 4) and map
/// picture (text 6), as `EESMMediaStrings::ListMediaFiles` (005b4fd5) lists them, its movie
/// (text 3) left out, then its effects' sounds.
fn named_files(bytes: &[u8]) -> Result<Vec<NamedFile>, String> {
    let parsed = scenario::Scenario::parse(bytes).map_err(|e| format!("scenario: {e:?}"))?;
    let text = |at: usize| {
        String::from_utf8_lossy(parsed.header.texts[at]).trim_end_matches('\0').to_owned()
    };
    let briefing: [NamedFile; 2] = [
        (Names::Briefing, SOUNDS, text(4), &SOUND_EXTENSIONS),
        (Names::Briefing, SCENARIOS, text(6), &PICTURE_EXTENSIONS),
    ];
    let mut named: Vec<NamedFile> =
        briefing.into_iter().filter(|(_, _, name, _)| !name.is_empty() && name != NONE).collect();
    let sounds = effect_sounds(bytes)?;
    let count = named.len() + sounds.len();
    named.extend(sounds.into_iter().map(|s| (Names::Effect, SOUNDS, s, &SOUND_EXTENSIONS[..])));
    assert_eq!(named.len(), count, "each sound follows");
    assert!(named.iter().all(|(_, _, name, _)| !name.is_empty()), "each has a name");
    Ok(named)
}

/// The names `name` may have: itself when it ends in one of `extensions`, else with each.
fn candidates(name: &str, extensions: &[&str]) -> Vec<String> {
    let lower = name.to_lowercase();
    let whole = extensions.iter().any(|e| lower.ends_with(e));
    let tried: Vec<String> = if whole {
        vec![name.to_owned()]
    } else {
        extensions.iter().map(|e| format!("{name}{e}")).collect()
    };
    assert!(!tried.is_empty(), "something to look for");
    assert!(tried.len() <= extensions.len(), "one for each extension at most");
    tried
}

/// The first of `name`'s candidates that is a file in `folder`, with its bytes. Names are
/// compared ignoring case, as on the original's Windows: a scenario names `British3_N1.mp3`
/// and the campaign's folder holds `british3_n1.mp3`, which a Linux file system tells apart.
fn loose_file(folder: &Path, name: &str, extensions: &[&str]) -> Option<(String, Vec<u8>)> {
    let tried = candidates(name, extensions);
    if let Some(found) =
        tried.iter().find_map(|file| Some((file.clone(), std::fs::read(folder.join(file)).ok()?)))
    {
        return Some(found);
    }
    let mut entries: Vec<_> = std::fs::read_dir(folder).ok()?.flatten().map(|e| e.path()).collect();
    entries.sort();
    let found = tried.into_iter().find_map(|file| {
        let path = entries.iter().find(|path| {
            path.file_name().is_some_and(|f| f.to_string_lossy().eq_ignore_ascii_case(&file))
        })?;
        Some((file, std::fs::read(path).ok()?))
    });
    assert!(found.as_ref().is_none_or(|(file, _)| !file.is_empty()), "a file's name");
    found
}

/// Whether the game's archive at `path` holds one of `name`'s candidates under `directory`
/// (its own fanfares, say), so a campaign need not carry it. Without the archive nothing can
/// be told missing, and the file counts as the game's **[port]**.
fn archived(path: &Path, directory: &str, name: &str, extensions: &[&str]) -> bool {
    in_archive(path, directory, name, extensions).unwrap_or(true)
}

/// Whether the archive at `path` holds one of `name`'s candidates under `directory`; `None`
/// without the archive.
fn in_archive(path: &Path, directory: &str, name: &str, extensions: &[&str]) -> Option<bool> {
    let bytes = std::fs::read(path).ok()?;
    let archive = ssa::Archive::parse(&bytes).ok()?;
    let wanted: Vec<String> = candidates(name, extensions)
        .iter()
        .map(|file| format!("{directory}{file}").to_lowercase())
        .collect();
    assert!(wanted.iter().all(|w| w.starts_with(directory)), "under the directory");
    Some(archive.entries().flatten().any(|e| {
        let entry = String::from_utf8_lossy(e.name).to_lowercase().replace('/', "\\");
        wanted.iter().any(|w| entry == *w || entry == format!("data\\{w}"))
    }))
}

/// Whether the scenario `stem` is in the game's folders (`FSPath::FindFile` of
/// `Scenarios\<stem>.scn`): a file of the scenarios' folder, or one in the game's archive.
pub fn scenario_on_disk(folders: &Folders, stem: &str) -> bool {
    assert!(!stem.contains('\0'), "a file's name");
    let loose = folders.scenarios.join(format!("{stem}.scn")).is_file();
    loose || in_archive(&folders.archive, SCENARIOS, stem, &[".scn"]) == Some(true)
}

/// Whether the copy of scenario `stem` in the campaign archive `bytes` sums to something else
/// than the scenarios' folder's own (`ScanCampaignAndScenarioFiles_0067483e` adds the bytes of
/// each, `SumGameFileChecksum_00534814`); a copy that is not there differs from nothing.
pub fn copy_differs(bytes: &[u8], folders: &Folders, stem: &str) -> bool {
    let name = format!("{stem}.scn");
    let Ok(loose) = std::fs::read(folders.scenarios.join(&name)) else { return false };
    let Ok(archive) = ssa::Archive::parse(bytes) else { return false };
    let Ok(copy) = crate::campaigns::entry(&archive, &entry(SCENARIOS, &name)) else {
        return false;
    };
    let sum = |b: &[u8]| b.iter().fold(0u32, |sum, byte| sum.wrapping_add(u32::from(*byte)));
    let differs = sum(&loose) != sum(&copy);
    assert!(!differs || loose != copy, "other bytes");
    differs
}

#[cfg(test)]
mod tests {
    use super::Draft;

    fn draft(scenarios: &[&str]) -> Draft {
        let mut draft = Draft::new(&|id| format!("string {id:#x}"));
        scenarios.iter().for_each(|s| assert!(draft.add(s)));
        draft
    }

    /// New takes the four texts; Add appends once; Remove takes a stem out; Move goes one
    /// place either way, refuses past the ends, and a move of two goes one, as `MoveScenario`
    /// puts the stem back one before its target; Validate wants a name, then a scenario.
    #[test]
    fn the_list_edits_as_the_behavior_does() {
        let mut d = draft(&[]);
        assert_eq!((d.name.as_str(), d.email.as_str()), ("string 0x1bd1", "string 0x1bd2"));
        assert_eq!(d.description, "string 0x1bd4");
        assert_eq!(d.validate(), Err(super::NO_SCENARIO));
        let mut d2 = d.clone();
        d2.name.clear();
        assert_eq!(d2.validate(), Err(super::NO_NAME));
        for s in ["a", "b", "c", "d"] {
            assert!(d.add(s));
        }
        assert!(!d.add("b"), "once");
        assert!(d.move_by("a", 1));
        assert_eq!(d.scenarios, ["b", "a", "c", "d"]);
        assert!(d.move_by("b", 2));
        assert_eq!(d.scenarios, ["a", "b", "c", "d"], "two places go one");
        assert!(!d.move_by("a", -1) && !d.move_by("d", 1), "not past the ends");
        assert!(d.move_by("d", -1));
        assert_eq!(d.scenarios, ["a", "b", "d", "c"]);
        assert!(d.remove("b") && !d.remove("b"));
        assert_eq!(d.validate(), Ok(()));
        assert!(d.changed);
    }

    /// With the user's data: a campaign of two of the British campaign's scenarios, its sounds
    /// in a folder of their own without the archive's prefix, saved as the editor saves one,
    /// reads back through the campaign reader with its tags and list, each scenario's bytes
    /// under `scenarios\een1ve1s_` and each sound its media effects play under `sounds\`.
    #[test]
    fn a_saved_campaign_reads_back() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let british = root.join("game/campaigns/EETheBritish");
        let Ok(listing) = std::fs::read_dir(british.join("scenarios")) else { return };
        let mut stems: Vec<String> = listing
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_str()?.strip_suffix(".scn")?.to_owned();
                Some(name.strip_prefix("een1ve1s_").unwrap_or(&name).to_owned())
            })
            .collect();
        stems.sort();
        stems.truncate(2);
        let copies = std::env::temp_dir().join(format!("campaign-files-{}", std::process::id()));
        for folder in ["sounds", "scenarios"] {
            std::fs::create_dir_all(copies.join(folder)).unwrap();
            for file in std::fs::read_dir(british.join(folder)).unwrap().flatten() {
                let name = file.file_name().to_string_lossy().into_owned();
                let bare = name.strip_prefix("een1ve1s_").unwrap_or(&name).to_owned();
                std::fs::copy(file.path(), copies.join(folder).join(bare)).unwrap();
            }
        }
        let folders = super::Folders {
            scenarios: copies.join("scenarios"),
            sounds: copies.join("sounds"),
            archive: super::Folders::of(&root).archive,
        };
        let mut d = draft(&stems.iter().map(String::as_str).collect::<Vec<_>>());
        d.civilization = "British".to_owned();
        let bytes = d.archive(&folders).unwrap();
        std::fs::remove_dir_all(&copies).unwrap();
        let back = Draft::load(&bytes).unwrap();
        assert_eq!(back.scenarios, stems, "the list in order");
        assert_eq!((back.name, back.civilization), (d.name.clone(), d.civilization.clone()));
        let archive = ssa::Archive::parse(&bytes).unwrap();
        let entry = super::entry("scenarios\\", &format!("{}.scn", stems[0]));
        let saved = crate::campaigns::entry(&archive, &entry).unwrap();
        let original =
            std::fs::read(british.join(format!("scenarios/een1ve1s_{}.scn", stems[0]))).unwrap();
        assert_eq!(saved, original, "the scenario's bytes");
        let carried =
            archive.entries().flatten().filter(|e| e.name.starts_with(b"sounds\\")).count();
        let played = super::effect_sounds(&original).unwrap().len();
        assert!(carried >= 1 && played >= 1, "the voices the first scenario plays: {carried}");
        let named = super::named_files(&original).unwrap();
        for directory in ["sounds\\", "scenarios\\"] {
            let (_, _, name, extensions) = named.iter().find(|(_, d, ..)| *d == directory).unwrap();
            let held = super::candidates(name, extensions).iter().any(|file| {
                crate::campaigns::entry(&archive, &super::entry(directory, file)).is_ok()
            });
            assert!(held, "the briefing's {name}");
        }
    }
}
