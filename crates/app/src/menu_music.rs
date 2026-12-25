//! The menus' music (`notes/sound.md` 7.2). Each form names a music file (`dbuiforms`
//! `music_file`: `sounds\EEIntro.mp3` for nearly every menu). When a form shows
//! (`UIForm::Activate`, lle:1006f917), the name `none` stops the music, an empty name leaves
//! it alone, and any other name starts it if it is not the one already playing
//! (`UIManager::StartMusic`, lle:10079031): loaded in category 0 and played looping at the
//! music volume, centred (`UIManager` slot at lle:10079786), so a loop starts at a random place
//! as every looping sound does. Moving between menus that name the same file keeps it playing.
//!
//! The files are MP3s, decoded by `crate::mp3_voice` into 44.1 kHz stereo
//! WAVs for the speaker's bank, once, when the menus load.

use std::collections::BTreeMap;

/// The name that stops the music (lle:100d8f84).
const STOP: &str = "none";
/// The largest music file read: the install's are 1 to 4 megabytes.
const FILE_BYTES_MAX: u64 = 16 << 20;

/// Each of `forms`' music file names (`dbuiforms` `music_file`, as written), by form id.
pub fn of_forms(root: &std::path::Path, forms: &[i32]) -> BTreeMap<i32, String> {
    use db::generated::dbuiforms::{RECORD_BYTES, Row};
    let bytes = std::fs::read(root.join("game/data/db/dbuiforms.dat")).unwrap_or_default();
    let Ok(table) = db::Table::parse(&bytes, RECORD_BYTES) else { return BTreeMap::new() };
    let named: BTreeMap<i32, String> = (0..table.count())
        .filter_map(|n| table.record(n).and_then(Row::new))
        .filter(|r| forms.contains(&r.form_id()))
        .map(|r| (r.form_id(), String::from_utf8_lossy(r.music_file()).into_owned()))
        .collect();
    assert!(named.len() <= forms.len(), "a name per form at most");
    assert!(named.keys().all(|f| forms.contains(f)), "only the forms asked for");
    named
}

/// The base name of a form's music file (`sounds\EEIntro.mp3` is `EEIntro.mp3`).
fn base(name: &str) -> &str {
    let based = name.rsplit(['\\', '/']).next().unwrap_or(name);
    assert!(!based.contains(['\\', '/']), "a file's own name");
    assert!(based.len() <= name.len(), "part of the name");
    based
}

/// Every music file `names` names, found in the game's sounds (ignoring case), decoded and kept
/// as a WAV under its base name. A file that cannot be found or decoded is left out, and the
/// menus are silent where they would play it.
pub fn bank<'n>(
    root: &std::path::Path,
    names: impl Iterator<Item = &'n String>,
) -> crate::speaker::Bank {
    let folder = root.join("game/data/sounds");
    let mut bank: crate::speaker::Bank = Vec::new();
    for name in names.map(|n| base(n)) {
        if name.is_empty() || name == STOP || bank.iter().any(|(n, _)| n == name) {
            continue;
        }
        let Some(path) = crate::voices::find(&folder, name) else { continue };
        let small = std::fs::metadata(&path).is_ok_and(|m| m.len() <= FILE_BYTES_MAX);
        let Some(bytes) = std::fs::read(&path).ok().filter(|_| small) else { continue };
        let rate = crate::speaker::RATE;
        let Some(samples) = crate::mp3_voice::decode_sound(&bytes, rate) else { continue };
        bank.push((name.to_owned(), crate::voices::wav_of(&samples, rate)));
    }
    assert!(bank.iter().all(|(_, b)| sound::Wav::parse(b).is_ok()), "the bank holds WAVs");
    assert!(bank.iter().all(|(n, _)| !n.is_empty() && n != STOP), "named music");
    bank
}

/// Every sound file the controls of the user's `dbuicontrols` name (`sound_file`), as base names:
/// the buttons' clicks, which the menus play as a press goes down (`crate::interface_sounds`).
pub fn button_names(root: &std::path::Path) -> Vec<String> {
    use db::generated::dbuicontrols::{RECORD_BYTES, Row};
    let bytes = std::fs::read(root.join("game/data/db/dbuicontrols.dat")).unwrap_or_default();
    let Ok(table) = db::Table::parse(&bytes, RECORD_BYTES) else { return Vec::new() };
    let mut names: Vec<String> = (0..table.count())
        .filter_map(|n| table.record(n).and_then(Row::new))
        .map(|r| world_builder::files::base(r.sound_file()))
        .filter(|n| !n.is_empty())
        .collect();
    names.sort();
    names.dedup();
    assert!(names.len() < 1 << 8, "a few sound files");
    assert!(names.iter().all(|n| !n.contains(['/', '\\'])), "base names");
    names
}

/// The lobby's sound `file` (`ButtonClick.wav` and the staging room's event sounds), under its
/// lower-case base name.
fn lobby_sound(root: &std::path::Path, file: &str) -> Option<(String, Vec<u8>)> {
    let folders = crate::won::lan_folders::Folders::find(root)?;
    let file_path = std::path::Path::new("sounds").join(file);
    let path = folders
        .theme
        .iter()
        .chain(std::iter::once(&folders.base))
        .map(|f| f.join(&file_path))
        .find(|p| p.exists())?;
    let bytes = std::fs::read(path).ok().filter(|b| sound::Wav::parse(b).is_ok())?;
    assert!(bytes.len() < 1 << 24, "a short sound");
    Some((file.to_lowercase(), bytes))
}

/// Every sound of the lobby the port plays: the button click and the room's events.
fn lobby_sounds(root: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let files = crate::interface_sounds::LOBBY_FILES;
    let loaded: Vec<(String, Vec<u8>)> =
        files.iter().filter_map(|f| lobby_sound(root, f)).collect();
    assert!(loaded.len() <= files.len(), "a sound a file");
    loaded
}

/// What the menus play: the forms' music names, the music playing with its voice, and, once
/// loaded, the speaker it plays through.
#[derive(Debug, Default)]
pub struct MenuMusic {
    by_form: BTreeMap<i32, String>,
    playing: Option<(String, sound::Handle)>,
    speaker: Option<crate::speaker::Speaker<'static>>,
    /// The `dbsounds` records the menus play by position (the volume test's four), by base name.
    records: Vec<(u16, String)>,
}

impl MenuMusic {
    pub fn new(by_form: BTreeMap<i32, String>) -> MenuMusic {
        let music = MenuMusic { by_form, playing: None, speaker: None, records: Vec::new() };
        assert!(music.playing.is_none(), "silent until a form shows");
        assert!(music.by_form.len() < 1 << 16, "a bounded table");
        music
    }

    /// The menu forms' music from the user's data under `root`, decoded, with a speaker of its
    /// own (`muted` opens no output). The decoded music lives as long as the menus, which is
    /// the whole run of a menus process (a game starts as a process of its own), so its bank
    /// is given that lifetime once rather than threaded through the event loop.
    pub fn load(root: &std::path::Path, muted: bool) -> MenuMusic {
        let by_form = of_forms(root, &crate::menus::SHOWN);
        let mut sounds = bank(root, by_form.values());
        sounds.extend(crate::speaker::bank(root, button_names(root).iter().map(String::as_str)));
        sounds.extend(crate::speaker::bank(
            root,
            [crate::interface_sounds::CIV_MOVED, crate::interface_sounds::CIV_REFUSED].into_iter(),
        ));
        sounds.extend(lobby_sounds(root));
        let table = crate::game_sounds::load_sounds(root);
        let records: Vec<(u16, String)> = crate::interface_sounds::VOLUME_TEST
            .iter()
            .filter_map(|p| Some((*p, table.get(usize::from(*p))?.as_ref()?.name.clone())))
            .collect();
        sounds.extend(crate::speaker::bank(root, records.iter().map(|(_, n)| n.as_str())));
        let music: &'static crate::speaker::Bank = Box::leak(Box::new(sounds));
        let mut loaded = MenuMusic::new(by_form);
        loaded.records = records;
        loaded.speaker = Some(crate::speaker::Speaker::new(music, muted));
        assert!(loaded.speaker.is_some(), "a speaker for the music");
        assert!(music.iter().all(|(n, _)| !n.is_empty()), "named sounds");
        loaded
    }

    /// Plays the control or lobby sound `name` (a base name) once, at full volume, if the bank
    /// has it; returns whether it started.
    pub fn play(&mut self, name: &str) -> bool {
        assert!(!name.is_empty(), "a sound has a name");
        let Some(speaker) = self.speaker.as_mut() else { return false };
        let started = speaker.play(name);
        assert!(self.speaker.is_some(), "the speaker is kept");
        started
    }

    /// Plays the `dbsounds` record at `position` if the menus loaded it (the volume test's).
    pub fn play_record(&mut self, position: u16) -> bool {
        let name = self.records.iter().find(|(p, _)| *p == position).map(|(_, n)| n.clone());
        let started = name.is_some_and(|n| self.play(&n));
        assert!(!started || self.records.iter().any(|(p, _)| *p == position), "a loaded record");
        started
    }

    /// A menus frame with `form` showing and the music `asked` (volume, on): the form decides
    /// the music, and the speaker is fed.
    pub fn frame(&mut self, form: i32, asked: (u32, bool)) {
        let Some(mut speaker) = self.speaker.take() else { return };
        self.follow(form, asked, &mut speaker);
        speaker.pump();
        self.speaker = Some(speaker);
        assert!(self.speaker.is_some(), "the speaker is kept");
        assert!(asked.1 || self.playing.is_none(), "music off is silent");
    }

    /// The name playing, if any.
    pub fn playing(&self) -> Option<&str> {
        let name = self.playing.as_ref().map(|(n, _)| n.as_str());
        assert!(name.is_none_or(|n| !n.is_empty()), "a named file");
        assert!(name != Some(STOP), "the stop word never plays");
        name
    }

    /// Form `form` shows (`UIForm::Activate`): `none` stops the music; another name starts it
    /// unless it is already playing; an empty name or a form with none leaves it. `volume` is
    /// the music volume (0 to [`sound::FULL`]) and `on` the music option. Returns whether a
    /// voice was started.
    pub fn follow(
        &mut self,
        form: i32,
        (volume, on): (u32, bool),
        speaker: &mut crate::speaker::Speaker<'_>,
    ) -> bool {
        let name = self.by_form.get(&form).map_or("", |n| base(n));
        if !on || name == STOP {
            if let Some((_, voice)) = self.playing.take() {
                speaker.stop(voice);
            }
            return false;
        }
        if name.is_empty() || self.playing() == Some(name) {
            // The music playing takes the volume as it changes (the settings screen's slider
            // sets the conductor's volume as it moves, `EEUIEGSEMusicVolumeSlider` 005c68b7).
            if let Some((_, voice)) = self.playing.as_ref() {
                speaker.set(*voice, volume.min(sound::FULL));
            }
            return false;
        }
        if let Some((_, voice)) = self.playing.take() {
            speaker.stop(voice);
        }
        let cue = sound::Cue { looping: true, ..sound::Cue::plain(volume.min(sound::FULL)) };
        let started = speaker.start(name, cue);
        self.playing = started.map(|voice| (name.to_owned(), voice));
        assert!(self.playing.is_none() || started.is_some(), "playing only what started");
        assert!(name != STOP, "the stop word is never started");
        started.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::{MenuMusic, bank, of_forms};

    /// The menus name `EEIntro.mp3`, which decodes into the speaker's bank; showing the main
    /// menu starts it looping, the single-player menu (the same file) keeps it, a form whose
    /// music is `none` stops it, and with the music option off nothing plays. The speaker is
    /// muted, as every test's is.
    #[test]
    fn the_menus_play_their_music() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/sounds/eeintro.mp3").exists() {
            eprintln!("no menu music; skipping");
            return;
        }
        let forms = of_forms(&root, &[12, 6, 3]);
        assert!(forms[&12].ends_with("EEIntro.mp3"), "the main menu's music");
        assert_eq!(forms[&3], "none", "the in-game save screen's");
        let music = bank(&root, forms.values());
        if music.is_empty() {
            eprintln!("no MP3 decoder on this platform; skipping");
            return;
        }
        let mut speaker = crate::speaker::Speaker::new(&music, true);
        let mut menus = MenuMusic::new(forms);
        assert!(menus.follow(12, (200, true), &mut speaker), "the main menu starts it");
        assert_eq!(menus.playing(), Some("EEIntro.mp3"));
        assert!(!menus.follow(6, (200, true), &mut speaker), "the same file plays on");
        assert!(menus.playing().is_some(), "still playing");
        assert!(!menus.follow(3, (200, true), &mut speaker), "none stops it");
        assert!(menus.playing().is_none(), "stopped");
        assert!(!menus.follow(12, (200, false), &mut speaker), "music off: silent");
        speaker.pump();
    }
}
