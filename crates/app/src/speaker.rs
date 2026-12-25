//! The live view's sound: the effects the interface plays, mixed by `sound` and played through
//! the platform's output, kept about a quarter of a second ahead of playback.

/// The output rate.
pub const RATE: u32 = 44_100;
/// Samples kept queued ahead at most: a quarter of a second of stereo. Sound is mixed on the
/// frame's thread, so the queue must outlast the longest frame: a tenth of a second ran dry, and
/// skipped, under a lobby frame drawn in software at a large window size (over 100 ms at
/// 3024 by 1964).
const AHEAD: usize = (RATE as usize / 4) * 2;
/// Samples kept queued ahead at first: a tenth of a second. A new sound starts up to the queue's
/// length late, so it is no longer than this machine's frames need: each time the output runs
/// dry ([`deeper`]) it grows, and an output that does not say keeps the most from the start.
const AHEAD_FIRST: usize = (RATE as usize / 10) * 2;
const _: () = assert!(AHEAD % 2 == 0 && AHEAD_FIRST % 2 == 0, "whole stereo frames");
const _: () = assert!(AHEAD_FIRST < AHEAD, "room to grow");

/// The samples to keep ahead once the output has run dry with `ahead`: half as many again, at
/// most [`AHEAD`].
fn deeper(ahead: usize) -> usize {
    let grown = ((ahead + ahead / 2) & !1).min(AHEAD);
    assert!(grown >= ahead, "never shorter");
    assert!(grown > ahead || ahead == AHEAD, "longer until the most");
    grown
}

/// The sounds loaded for the session: each base name and its WAV file's bytes.
pub type Bank = Vec<(String, Vec<u8>)>;

/// Loads every named sound from `game/data/sounds` under `root`, once each; missing ones are
/// left out.
pub fn bank<'n>(root: &std::path::Path, names: impl Iterator<Item = &'n str>) -> Bank {
    let mut bank: Bank = Vec::new();
    for name in names {
        if bank.iter().any(|(n, _)| n == name) {
            continue;
        }
        // The data names sounds with their extension (`sounds\\button1.wav`); a bare name gets one.
        let file = if name.ends_with(".wav") { name.to_owned() } else { format!("{name}.wav") };
        let path = root.join("game/data/sounds").join(&file);
        if let Some(bytes) = std::fs::read(path).ok().filter(|b| sound::Wav::parse(b).is_ok()) {
            bank.push((name.to_owned(), bytes));
        }
    }
    assert!(bank.iter().all(|(_, b)| sound::Wav::parse(b).is_ok()), "the bank holds WAVs");
    assert!(bank.len() < 1 << 12, "a session's sounds");
    assert!(bank.iter().all(|(n, _)| !n.is_empty()), "sounds have names");
    bank
}

/// Plays sounds from a bank through the system's output, when there is one.
pub struct Speaker<'a> {
    audio: Option<platform::Audio>,
    mixer: sound::Mixer<'a>,
    bank: &'a [(String, Vec<u8>)],
    buffer: Vec<i16>,
    /// The samples kept queued ahead, and the times the output had run dry when last asked.
    ahead: usize,
    underruns: Option<u64>,
    /// Where each unit near the camera was last frame (`crate::unit_sounds`).
    pub heard: crate::unit_sounds::Heard,
    /// The effects that sounded last frame (`crate::effect_sounds`).
    pub effects_heard: crate::effect_sounds::Heard,
    /// The sound volume option, 0 to 100 (`SESoundManager::SetMasterVolume` with the slider
    /// over 100), applied as the mixer's master volume.
    volume_percent: u32,
    /// The in-game music, added over the effects (`crate::game_music`), when a game plays it.
    pub music: Option<crate::game_music::Music>,
    /// The sound and music volumes a briefing's movie took to nothing, to give back when it
    /// ends (`RTSGraphics::HandleMessage` 0050ff22, messages 0x40c and 0x40d).
    quieted: Option<(u32, f32)>,
}

impl std::fmt::Debug for Speaker<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        assert!(self.bank.len() < 1 << 20, "a bounded bank");
        assert!(self.bank.iter().all(|(name, _)| !name.is_empty()), "named sounds");
        write!(f, "Speaker({} sounds)", self.bank.len())
    }
}

impl<'a> Speaker<'a> {
    /// A speaker over `bank`; `muted` (`--mute`, and every headless run: a capture, a
    /// benchmark, the tests) never opens the audio output, and mixes into nothing.
    pub fn new(bank: &'a [(String, Vec<u8>)], muted: bool) -> Speaker<'a> {
        let audio = if muted { None } else { platform::Audio::open(RATE).ok() };
        let underruns = audio.as_ref().and_then(platform::Audio::underruns);
        let mut speaker = Speaker {
            audio,
            ahead: if underruns.is_some() { AHEAD_FIRST } else { AHEAD },
            underruns,
            mixer: sound::Mixer::new(RATE),
            bank,
            buffer: vec![0; AHEAD],
            heard: crate::unit_sounds::Heard::new(),
            effects_heard: crate::effect_sounds::Heard::new(),
            volume_percent: 100,
            music: None,
            quieted: None,
        };
        // The "Max Number Of Sounds (percent)" option, at its default.
        speaker.set_channels_percent(crate::game_sounds::SOUNDS_PERCENT);
        assert_eq!(speaker.buffer.len() % 2, 0, "whole stereo frames");
        assert_eq!(speaker.mixer.playing(), 0, "silent at the start");
        assert!(speaker.heard.is_empty(), "no unit heard yet");
        assert!(!muted || speaker.audio.is_none(), "a muted speaker opens no output");
        speaker
    }

    /// Starts the sound named `name` (a base name), if the bank has it; returns whether it did.
    pub fn play(&mut self, name: &str) -> bool {
        assert!(!name.is_empty(), "a sound has a name");
        let Some((_, bytes)) = self.bank.iter().find(|(n, _)| n == name) else { return false };
        let Ok(wav) = sound::Wav::parse(bytes) else { return false };
        assert!(self.bank.iter().any(|(n, _)| n == name), "a sound from the bank");
        let started = self.mixer.play(wav, 200);
        assert!(self.mixer.playing() <= sound::VOICES_MAX, "within the mixer's voices");
        assert!(!started || self.mixer.playing() > 0, "a started sound plays");
        started
    }

    /// Starts the sound named `name` at full volume in the urgent category (49, priority 0),
    /// as `EELoadSound` plays the triggers' voices and played sounds: it takes a less
    /// important sound's channel when none is free. Returns whether it did.
    pub fn play_urgent(&mut self, name: &str) -> bool {
        assert!(!name.is_empty(), "a sound has a name");
        let started = self.start(name, sound::Cue::urgent(sound::FULL));
        assert!(started.is_none_or(|h| self.mixer.sounding(h)), "an urgent one-shot sounds");
        assert!(self.mixer.playing() <= sound::VOICES_MAX, "within the mixer's voices");
        started.is_some()
    }

    /// Starts the sound named `name` as `cue` asks (its volume, pan, record and instance
    /// limit), by the mixer's channel rules; `None` when the bank lacks it or it gets no
    /// channel.
    pub fn start(&mut self, name: &str, cue: sound::Cue) -> Option<sound::Handle> {
        assert!(!name.is_empty(), "a sound has a name");
        assert!(cue.volume <= sound::FULL, "a volume within full");
        let (_, bytes) = self.bank.iter().find(|(n, _)| n == name)?;
        let wav = sound::Wav::parse(bytes).ok()?;
        let started = self.mixer.start(wav, cue);
        assert!(started.is_none_or(|h| self.mixer.active(h)), "a started voice plays");
        started
    }

    /// Changes a playing voice's volume, keeping it centred; false once it has ended.
    pub fn set(&mut self, voice: sound::Handle, volume: u32) -> bool {
        assert!(volume <= sound::FULL, "a volume within full");
        let set = self.mixer.set(voice, volume, 0);
        assert!(!set || self.mixer.active(voice), "only a playing voice changes");
        set
    }

    /// Places a playing or waiting voice afresh, its volume, pan and pitch; false once it has
    /// ended.
    pub fn place(&mut self, voice: sound::Handle, (volume, pan): (u32, i32), pitch: f32) -> bool {
        assert!(volume <= sound::FULL, "a volume within full");
        let set = self.mixer.set(voice, volume, pan)
            && self.mixer.set_pitch(voice, sound::placement::pitch_value(pitch).max(1));
        assert!(!set || self.mixer.active(voice), "only a playing voice changes");
        set
    }

    /// Whether `voice` still plays.
    pub fn sounding(&self, voice: sound::Handle) -> bool {
        let active = self.mixer.active(voice);
        assert!(!active || self.mixer.playing() > 0, "a voice playing is counted");
        active
    }

    /// Stops every one-shot sound, as a cinematic's start and finish do
    /// (`SESoundManager::StopAllOneShotSounds`); looping sounds go on.
    pub fn stop_one_shots(&mut self) {
        let before = self.mixer.playing();
        let stopped = self.mixer.stop_one_shots();
        assert_eq!(self.mixer.playing() + stopped, before, "each stopped sound was playing");
        assert!(self.mixer.playing() <= sound::VOICES_MAX, "within the voices");
    }

    pub fn stop(&mut self, voice: sound::Handle) {
        self.mixer.stop(voice);
        assert!(!self.mixer.active(voice), "stopped");
        assert!(self.mixer.playing() <= sound::VOICES_MAX, "within the voices");
    }

    /// A briefing's movie starts: the sound volume and the music's go to nothing, the values
    /// kept (message 0x40c keeps the sound manager's `+0x6c` and the music's slot 0xbc, then
    /// sets both to 0). The movie's own sound is the library's and is not touched.
    pub fn quiet_for_movie(&mut self) {
        assert!(self.quieted.is_none(), "one movie at a time");
        let music = self.music.as_ref().map_or(1.0, crate::game_music::Music::volume);
        self.quieted = Some((self.volume_percent, music));
        self.set_volume_percent(0);
        if let Some(song) = self.music.as_mut() {
            song.set_volume(0.0);
        }
        assert_eq!(self.volume_percent, 0, "silent while the movie plays");
    }

    /// The movie ended or was skipped: both volumes come back (message 0x40d).
    pub fn restore_after_movie(&mut self) {
        let Some((sound, music)) = self.quieted.take() else { return };
        self.set_volume_percent(sound);
        if let Some(song) = self.music.as_mut() {
            song.set_volume(music);
        }
        assert!(self.quieted.is_none(), "given back once");
        assert_eq!(self.volume_percent, sound, "the sound volume as it was");
    }

    /// The sound volume option, 0 to 100: the mixer's master volume, which scales what is
    /// heard without changing the volumes the channel rules compare.
    pub fn set_volume_percent(&mut self, percent: u32) {
        self.volume_percent = percent.min(100);
        self.mixer.set_master(self.volume_percent * sound::FULL / 100);
        assert!(self.volume_percent <= 100, "at most full");
        assert!(percent > 100 || self.volume_percent == percent, "kept");
    }

    /// The "Max Number Of Sounds (percent)" option; returns the channels it gives.
    pub fn set_channels_percent(&mut self, percent: u32) -> u32 {
        let channels = self.mixer.set_channels_percent(percent);
        assert!(channels >= sound::CHANNELS_MIN, "at least the minimum");
        assert_eq!(self.mixer.playing(), 0, "a new count starts silent");
        channels
    }

    /// Whether the speaker has an output: not muted, and one opened.
    pub fn heard(&self) -> bool {
        let heard = self.audio.is_some();
        assert!(!heard || !self.buffer.is_empty(), "an output has a mixing buffer");
        assert!(self.ahead >= AHEAD_FIRST && self.ahead <= AHEAD, "a queue within its bounds");
        heard
    }

    /// Mixes what the output needs to stay ahead of the frames, and pushes it.
    pub fn pump(&mut self) -> usize {
        let Some(audio) = self.audio.as_mut() else {
            // No output (muted, or none to open): a frame's worth is still mixed, into nothing,
            // so the sounds advance and a muted run's timings stay those of a heard one.
            let frame = (usize::try_from(RATE).unwrap_or(48_000) / 60 * 2).min(self.buffer.len());
            assert!(frame <= AHEAD && frame % 2 == 0, "a whole stereo frame's worth");
            self.mixer.mix(&mut self.buffer[..frame & !1]);
            if let Some(music) = self.music.as_mut() {
                music.mix_into(&mut self.buffer[..frame & !1]);
            }
            assert!(self.audio.is_none(), "mixed into nothing");
            return 0;
        };
        let underruns = audio.underruns();
        if underruns > self.underruns {
            self.underruns = underruns;
            self.ahead = deeper(self.ahead);
        }
        let wanted = self.ahead.saturating_sub(audio.queued()) & !1;
        assert!(self.buffer.len() >= wanted, "the buffer holds what is wanted");
        let chunk = &mut self.buffer[..wanted];
        self.mixer.mix(chunk);
        if let Some(music) = self.music.as_mut() {
            music.mix_into(chunk);
        }
        let pushed = audio.push(chunk);
        assert!(pushed <= wanted, "no more than was mixed");
        assert_eq!(pushed % 2, 0, "whole frames");
        pushed
    }
}

#[cfg(test)]
mod tests {
    use super::{AHEAD, AHEAD_FIRST, Speaker, bank, deeper};

    /// The queue grows from a tenth of a second to a quarter in three steps, in whole frames,
    /// and no further.
    #[test]
    fn the_queue_grows_each_time_it_runs_dry() {
        let steps: Vec<usize> =
            std::iter::successors(Some(AHEAD_FIRST), |a| Some(deeper(*a))).take(5).collect();
        assert_eq!(steps, [8820, 13_230, 19_844, AHEAD, AHEAD]);
        assert!(steps.iter().all(|s| s % 2 == 0), "whole stereo frames");
    }

    /// The buttons' click sound loads from the user's install and plays: a voice starts, and a
    /// pump mixes it into nothing, the test being muted as every headless run is.
    #[test]
    fn the_click_loads_and_plays() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/sounds/button1.wav").exists() {
            eprintln!("no game sounds; skipping");
            return;
        }
        // Named as the interface data names it, extension and all.
        let sounds = bank(&root, ["button1.wav", "button1.wav", "no such sound"].into_iter());
        assert_eq!(sounds.len(), 1, "loaded once; missing sounds left out");
        let mut speaker = Speaker::new(&sounds, true);
        assert!(speaker.play("button1.wav"), "it plays");
        assert!(!speaker.play("no such sound"), "what is not loaded does not");
        speaker.pump();
    }

    /// A briefing's movie takes the sound and music volumes to nothing and its end gives back
    /// exactly what they were (messages 0x40c and 0x40d); a second end changes nothing.
    #[test]
    fn a_movie_quiets_the_volumes_and_restores_them() {
        let sounds = Vec::new();
        let mut speaker = Speaker::new(&sounds, true);
        speaker.set_volume_percent(37);
        let mut music = crate::game_music::Music::new(std::path::Path::new("."), 1);
        music.set_volume_percent(64);
        speaker.music = Some(music);
        speaker.quiet_for_movie();
        assert_eq!(speaker.volume_percent, 0);
        assert_eq!(speaker.music.as_ref().map(crate::game_music::Music::volume), Some(0.0));
        speaker.restore_after_movie();
        assert_eq!(speaker.volume_percent, 37);
        let restored = speaker.music.as_ref().map(crate::game_music::Music::volume);
        assert!((restored.unwrap_or(0.0) - 0.64).abs() < 1e-6);
        speaker.restore_after_movie();
        assert_eq!(speaker.volume_percent, 37, "nothing kept, nothing changed");
    }
}
