//! The in-game music (`notes/sound.md` 7): the song the music manager names (`game_sounds.rs`,
//! a `dbmusic` file name) played from `Data/Music`: its segment (`<name>.sgt`), the style and
//! the instrument collection the segment names, composed and synthesized by
//! `sound::performance`. As the music thread does (`NextSong_005274a4`), the song playing fades
//! out, and only then does the new one start and fade in (`FadeOut_0052765e`, `FadeIn_005273fd`:
//! a thirtieth of full every 100 ms, `sound::music::Fade`); at a music volume of nothing
//! neither fades. The files are read when a song starts, every five to seven minutes.

/// Where the songs are, under the checkout.
pub const FOLDER: &str = "game/installed/Empire Earth/Data/Music";
/// Where the system keeps its General MIDI set, the Roland collection that DirectMusic's default
/// collection is (`GUID_DefaultGMCollection`): Windows' driver folder, as the original's
/// synthesizer loads it, and on macOS the same set in Core Audio's own files **[port]**. Read
/// where it is, never copied.
const GENERAL_SETS: [&str; 3] = [
    "C:\\Windows\\System32\\drivers\\gm.dls",
    "C:\\Windows\\SysWOW64\\drivers\\gm.dls",
    "/System/Library/Components/CoreAudio.component/Contents/Resources/gs_instruments.dls",
];
/// The largest music file read: the install's collections are 4 to 7 megabytes.
const FILE_BYTES_MAX: u64 = 32 << 20;

/// A song's three files.
#[derive(Debug)]
struct Files {
    segment: Vec<u8>,
    style: Vec<u8>,
    dls: Vec<u8>,
    /// The system's General MIDI set, empty when it has none.
    general: std::rc::Rc<[u8]>,
}

/// The system's General MIDI set, empty when there is none to read.
fn general_set() -> std::rc::Rc<[u8]> {
    let small = |p: &str| std::fs::metadata(p).is_ok_and(|m| m.len() <= FILE_BYTES_MAX);
    let found = GENERAL_SETS.iter().filter(|p| small(p)).find_map(|p| std::fs::read(p).ok());
    let set = found.unwrap_or_default();
    assert!(set.len() as u64 <= FILE_BYTES_MAX, "a bounded set");
    set.into()
}

impl Files {
    fn song(&self) -> Option<sound::performance::Song<'_>> {
        let song = sound::performance::Song::parse(&self.segment, &self.style, &self.dls).ok();
        let song = song.map(|s| s.with_general(&self.general));
        assert!(song.is_none() || !self.segment.is_empty(), "a song from a segment");
        assert!(self.dls.len() as u64 <= FILE_BYTES_MAX, "a bounded collection");
        song
    }
}

/// The file in `folder` that `utf16` names (as the music files name each other), or `name`
/// (ASCII) when given instead; case is ignored, as Windows ignores it.
fn find(folder: &std::path::Path, name: Result<&str, &[u8]>) -> Option<Vec<u8>> {
    let mut paths: Vec<std::path::PathBuf> =
        std::fs::read_dir(folder).ok()?.flatten().map(|e| e.path()).collect();
    paths.sort();
    let path = paths.into_iter().find(|p| {
        let Some(file) = p.file_name().and_then(|n| n.to_str()) else { return false };
        match name {
            Ok(ascii) => file.eq_ignore_ascii_case(ascii),
            Err(utf16) => sound::riff::name_is(utf16, file),
        }
    })?;
    let small = std::fs::metadata(&path).is_ok_and(|m| m.len() <= FILE_BYTES_MAX);
    let bytes = std::fs::read(&path).ok().filter(|_| small)?;
    assert!(bytes.len() as u64 <= FILE_BYTES_MAX, "a bounded file");
    assert!(path.starts_with(folder), "a file of the folder");
    Some(bytes)
}

/// Reads song `name` (a `dbmusic` file name such as `Pawns`) and the files its segment names.
fn load(folder: &std::path::Path, name: &str, general: &std::rc::Rc<[u8]>) -> Option<Files> {
    let segment = find(folder, Ok(&format!("{name}.sgt")))?;
    let parsed = sound::segment::Segment::parse(&segment).ok()?;
    let style = find(folder, Err(parsed.style))?;
    let dls = find(folder, Err(parsed.band.collection()?))?;
    let files = Files { segment, style, dls, general: general.clone() };
    let readable = files.song().is_some();
    assert!(!files.segment.is_empty(), "a segment was read");
    readable.then_some(files)
}

/// One song playing: its name, its files, its performance, and its stepped fade with the
/// frames rendered since it began.
#[derive(Debug)]
struct Playing {
    name: String,
    files: Files,
    performance: sound::performance::Performance,
    fade: Option<(sound::music::Fade, u64)>,
    /// The song's reverb (`SetReverbStyle`), when the song has a record.
    reverb: Option<Box<sound::reverb::Reverb>>,
}

impl Playing {
    /// Sets the performance's volume to the fade's step now, a share of the music `volume`;
    /// returns whether the fade is over.
    fn step(&mut self, volume: f32) -> bool {
        let Some((fade, frames)) = self.fade else { return true };
        let elapsed = frames * 1000 / u64::from(crate::speaker::RATE);
        let (level, over) = fade.at(u32::try_from(elapsed).unwrap_or(u32::MAX));
        let share = if volume > 0.0 { (level / volume).clamp(0.0, 1.0) } else { 0.0 };
        self.performance.fade_to(share, 0);
        if over {
            self.fade = None;
        }
        assert!((0.0..=1.0).contains(&share), "a share of the music volume");
        assert!(!over || self.fade.is_none(), "an ended fade is dropped");
        over
    }
}

/// The in-game music: the song playing, the one fading out, the song waiting for it to go,
/// and a buffer to render into.
#[derive(Debug)]
pub struct Music {
    folder: std::path::PathBuf,
    /// The system's General MIDI set, read once.
    general: std::rc::Rc<[u8]>,
    playing: Option<Playing>,
    leaving: Option<Playing>,
    waiting: Option<String>,
    /// The conductor's intensity at the last `follow`, for a song that starts later.
    intensity: u8,
    buffer: Vec<i16>,
    /// The music volume option, 0 to 1.
    volume: f32,
    seed: u32,
    /// Each song's `dbmusic` reverb values: input gain, high-frequency ratio, mix, time.
    reverbs: Vec<(String, [f32; 4])>,
    /// The music quality option, "Reverb Enabled" (`DAT_0091945b`: the settings screen's High
    /// sets it, Low clears it), which the sound system's start and the screen's OK and Cancel
    /// pass to the conductor before its volume (part-028, `EEUIEGSECancel` 005c64d1): off, the
    /// songs play without their reverb **[likely: the import's name is not read]**.
    pub reverb_on: bool,
}

/// The file of `Data/Music` that names a song of the player's own.
const ADDED_SONG_FILE: &str = "New Music.txt";
/// The most of a song's name the original's record holds (`dbmusic` 0x6c, 52 bytes with its
/// end).
const NAME_BYTES_MAX: usize = 51;

/// The player's own song (`LoadNewMusicTxt_004d3e81`): when `New Music.txt` is in the music
/// folder, its first word is the song's file name and the four numbers after it are its reverb's
/// values. `LoadMusicObjects_004d4150` then makes that one song, in every epoch, the whole list
/// in place of `dbmusic`'s.
pub fn added_song(root: &std::path::Path) -> Option<(String, [f32; 4])> {
    let path = root.join(FOLDER).join(ADDED_SONG_FILE);
    let small = std::fs::metadata(&path).is_ok_and(|m| m.len() <= FILE_BYTES_MAX);
    let text = std::fs::read(&path).ok().filter(|_| small)?;
    parse_added_song(&String::from_utf8_lossy(&text))
}

/// [`added_song`] from the file's text: words parted by white space, as `fscanf` reads them. A
/// number missing or not one is 0 **[port]** (the original leaves its memory unset), and
/// a text with no word names no song.
fn parse_added_song(text: &str) -> Option<(String, [f32; 4])> {
    let mut words = text.split_ascii_whitespace();
    let name: String = words.next()?.chars().take(NAME_BYTES_MAX).collect();
    let mut values = [0.0f32; 4];
    for value in &mut values {
        let word = words.next().and_then(|w| w.parse::<f32>().ok());
        *value = word.filter(|v| v.is_finite()).unwrap_or(0.0);
    }
    assert!(!name.is_empty(), "a word has letters");
    assert!(values.iter().all(|v| v.is_finite()), "numbers");
    Some((name, values))
}

/// `dbmusic`: each song's file name and the four values of its `SetReverbStyle` call
/// (`EEMusicObject` `+0x20` to `+0x2c`), or the player's own song's alone ([`added_song`]).
fn load_reverbs(root: &std::path::Path) -> Vec<(String, [f32; 4])> {
    use db::generated::dbmusic::{RECORD_BYTES, Row};
    if let Some(song) = added_song(root) {
        return vec![song];
    }
    let bytes = std::fs::read(root.join("game/data/db/dbmusic.dat")).unwrap_or_default();
    let Ok(table) = db::Table::parse(&bytes, RECORD_BYTES) else { return Vec::new() };
    let reverbs: Vec<(String, [f32; 4])> = (0..table.count())
        .filter_map(|n| table.record(n).and_then(Row::new))
        .map(|r| {
            let name = String::from_utf8_lossy(r.file_name()).into_owned();
            let values = [
                r.reverb_in_gain(),
                r.reverb_high_frequency_ratio(),
                r.reverb_mix_decibels(),
                r.reverb_time_milliseconds(),
            ];
            (name, values)
        })
        .collect();
    assert!(reverbs.len() <= table.count() as usize, "a record a song at most");
    reverbs
}

impl Music {
    pub fn new(root: &std::path::Path, seed: u32) -> Music {
        let music = Music {
            folder: root.join(FOLDER),
            general: general_set(),
            playing: None,
            leaving: None,
            waiting: None,
            intensity: 1,
            buffer: Vec::new(),
            volume: 1.0,
            seed,
            reverbs: load_reverbs(root),
            reverb_on: true,
        };
        assert!(music.playing.is_none(), "silent until a song is named");
        assert!(music.folder.ends_with("Music"), "the music folder");
        music
    }

    /// The music volume option, 0 to 100.
    pub fn set_volume_percent(&mut self, percent: u32) {
        self.volume = percent.min(100) as f32 / 100.0;
        assert!((0.0..=1.0).contains(&self.volume), "a volume");
        assert!(percent > 100 || (self.volume * 100.0 - percent as f32).abs() < 0.01, "kept");
    }

    /// The music volume now, 0 to 1 (kept while a briefing's movie holds it at nothing).
    pub fn volume(&self) -> f32 {
        assert!((0.0..=1.0).contains(&self.volume), "a volume");
        self.volume
    }

    /// Sets the music volume, 0 to 1, exactly (the value a movie's end restores).
    pub fn set_volume(&mut self, volume: f32) {
        assert!((0.0..=1.0).contains(&volume), "a volume");
        self.volume = volume;
    }

    /// The song playing, if any.
    pub fn playing(&self) -> Option<&str> {
        let name = self.playing.as_ref().map(|p| p.name.as_str());
        assert!(name.is_none_or(|n| !n.is_empty()), "a named song");
        assert!(self.playing.as_ref().is_none_or(|p| p.performance.volume() >= 0.0), "a volume");
        name
    }

    /// Follows the manager's song: a different name fades the playing song out, then starts
    /// the new one fading in; `None` (music off, or no song for the epoch) fades the music out.
    /// `intensity` is the conductor's (1 to 3). Returns whether a song started.
    pub fn follow(&mut self, name: Option<&str>, intensity: u8) -> bool {
        if let Some(playing) = self.playing.as_mut() {
            playing.performance.set_intensity(intensity);
        }
        self.intensity = intensity;
        let wanted = name.filter(|n| !n.is_empty());
        let named = self.waiting.as_deref().or(self.playing());
        if wanted == named {
            return false;
        }
        if let Some(old) = self.playing.take() {
            self.leave(old);
        }
        self.waiting = wanted.map(str::to_owned);
        let started = self.leaving.is_none() && self.begin();
        assert!(self.playing.is_none() || started, "a song plays only once begun");
        assert!(self.waiting.is_none() || self.leaving.is_some() || !started, "waits to leave");
        started
    }

    /// The song playing goes: fading out (`FadeOut_0052765e`), or at once when the music
    /// volume is nothing.
    fn leave(&mut self, mut old: Playing) {
        match sound::music::Fade::new(self.volume, false) {
            Some(fade) => {
                old.fade = Some((fade, 0));
                self.leaving = Some(old);
            }
            None => self.leaving = None,
        }
        assert!(self.playing.is_none(), "the song has left");
        assert!(self.leaving.as_ref().is_none_or(|l| l.fade.is_some()), "a leaving fade");
    }

    /// Starts the waiting song, fading in from silence (`FadeIn_005273fd`) unless the music
    /// volume is nothing. Returns whether it started.
    fn begin(&mut self) -> bool {
        let intensity = self.intensity;
        let Some(name) = self.waiting.take() else { return false };
        let Some(files) = load(&self.folder, &name, &self.general) else { return false };
        let Some(song) = files.song() else { return false };
        self.seed = self.seed.wrapping_mul(0x0001_0dcd).wrapping_add(1);
        let mut performance =
            sound::performance::Performance::new(&song, crate::speaker::RATE, self.seed);
        performance.set_intensity(intensity);
        let fade = sound::music::Fade::new(self.volume, true).map(|f| (f, 0));
        performance.fade_to(if fade.is_some() { 0.0 } else { 1.0 }, 0);
        let reverb =
            self.reverbs.iter().find(|(song, _)| song.eq_ignore_ascii_case(&name)).map(|(_, v)| {
                Box::new(sound::reverb::Reverb::new(v[0], v[1], v[2], v[3], crate::speaker::RATE))
            });
        let mut silent = [0i16; 2];
        performance.render(&song, &mut silent);
        self.playing = Some(Playing { name, files, performance, fade, reverb });
        assert!(self.playing().is_some(), "a song plays");
        assert!(self.waiting.is_none(), "nothing waits");
        true
    }

    /// Adds the music to `out` (stereo, already holding the effects), clipping. The fades step
    /// as the frames pass, and a song waiting starts once the one leaving has faded out.
    pub fn mix_into(&mut self, out: &mut [i16]) {
        assert_eq!(out.len() % 2, 0, "whole frames");
        if self.buffer.len() < out.len() {
            self.buffer.resize(out.len(), 0);
        }
        let (volume, reverb_on) = (self.volume, self.reverb_on);
        let frames = (out.len() / 2) as u64;
        for slot in [&mut self.playing, &mut self.leaving] {
            let Some(playing) = slot.as_mut() else { continue };
            playing.step(volume);
            if let Some((_, done)) = playing.fade.as_mut() {
                *done += frames;
            }
            let Some(song) = playing.files.song() else { continue };
            let buffer = &mut self.buffer[..out.len()];
            playing.performance.render(&song, buffer);
            if let Some(reverb) = playing.reverb.as_mut().filter(|_| reverb_on) {
                reverb.process(buffer);
            }
            for (o, m) in out.iter_mut().zip(buffer.iter()) {
                let sum = f32::from(*o) + f32::from(*m) * volume;
                #[allow(clippy::cast_possible_truncation, reason = "clamped to 16 bits")]
                let clipped = sum.clamp(-32_768.0, 32_767.0) as i16;
                *o = clipped;
            }
        }
        let gone = self.leaving.as_mut().is_some_and(|l| l.fade.is_none() || l.step(volume));
        if gone {
            self.leaving = None;
            self.begin();
        }
        assert!(self.buffer.len() >= out.len(), "a buffer for the output");
        assert!(self.leaving.as_ref().is_none_or(|l| l.fade.is_some()), "fading");
    }
}

#[cfg(test)]
mod tests {
    use super::Music;

    /// `New Music.txt`'s words: the name, then four numbers on their own lines or not; a number
    /// that is missing or is none is 0, and an empty file names no song.
    #[test]
    fn a_song_of_the_players_own() {
        let read = super::parse_added_song("Mine\r\n0\r\n0.25\r\n-8.5\r\n2000\r\n");
        assert_eq!(read, Some(("Mine".to_owned(), [0.0, 0.25, -8.5, 2000.0])));
        let short = super::parse_added_song("Mine 1.5 loud");
        assert_eq!(short, Some(("Mine".to_owned(), [1.5, 0.0, 0.0, 0.0])));
        assert_eq!(super::parse_added_song(" \r\n"), None);
    }

    /// Naming a song starts it from the user's files, fading in; it sounds within a few
    /// seconds; naming another fades the first out, then starts the second; naming none fades
    /// all out. Muted: the music is rendered into a buffer only.
    #[test]
    fn songs_start_and_change() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join(super::FOLDER).join("Pawns.sgt").exists() {
            eprintln!("no game music; skipping");
            return;
        }
        let mut music = Music::new(&root, 7);
        assert!(music.follow(Some("Pawns"), 1), "Pawns starts");
        assert!(!music.follow(Some("Pawns"), 1), "and plays on");
        let mut out = vec![0i16; 44_100 * 2];
        let mut loud = 0;
        for _ in 0..4 {
            out.fill(0);
            music.mix_into(&mut out);
            loud = loud.max(out.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0));
        }
        assert!(loud > 500, "it sounds ({loud})");
        assert!(!music.follow(Some("Rivers"), 2), "Rivers waits for Pawns to fade out");
        assert!(music.leaving.is_some() && music.playing().is_none(), "Pawns fades out first");
        for _ in 0..4 {
            music.mix_into(&mut out);
        }
        assert!(music.leaving.is_none(), "faded out in three seconds");
        assert_eq!(music.playing(), Some("Rivers"), "then Rivers starts");
        assert!(!music.follow(None, 2) && music.playing().is_none(), "music off");
        assert!(!music.follow(Some("No such song"), 2), "a missing song plays nothing");
    }
}
