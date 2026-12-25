//! The in-game music's playlists (`EEMusicManager`, `notes/sound.md` 7): `dbmusic` marks the
//! epochs each song plays in, and the manager keeps, per epoch, a queue it refills with a
//! shuffle of that epoch's songs whenever it runs dry (`FUN_004d42fa`) **[sure]**, so every song
//! of an epoch plays once before any plays again; the song taken is the last one drawn.
//!
//! [`Manager`] is `EEMusicManager`'s thread: a song, once started, plays for five to seven
//! minutes (a draw from the manager's generator) and is then replaced by the epoch's next one
//! (`FUN_005274a4`, from `EEMusicManager::Update`), drawn twice if the first is the song
//! already playing; the editor pauses it and starts the same song again; the conductor's
//! intensity follows the draw's request ([`intensity_of`]), a lower one only after a 5 s hold.
//! [`Fade`] is the thread's stepped fade in and out. The songs themselves are played by
//! [`crate::performance`].

use crate::random::Random;

/// The game's epochs, each with its own list.
pub const EPOCHS: usize = 14;
/// Songs the playlists hold at most.
pub const SONGS_MAX: usize = 32;

const _: () = assert!(EPOCHS <= 16, "an epoch mask fits sixteen bits");
const _: () = assert!(SONGS_MAX <= u8::MAX as usize, "a song number fits a byte");

/// The songs (by `dbmusic` position) and, per epoch, the queue still to play.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Playlists {
    /// Per song, its `dbmusic` position and a bit per epoch it plays in.
    songs: [(u8, u16); SONGS_MAX],
    count: u8,
    queues: [[u8; SONGS_MAX]; EPOCHS],
    lengths: [u8; EPOCHS],
}

impl Default for Playlists {
    fn default() -> Playlists {
        let made = Playlists::new();
        assert_eq!(made.count, 0, "no songs yet");
        made
    }
}

impl Playlists {
    pub fn new() -> Playlists {
        let made = Playlists {
            songs: [(0, 0); SONGS_MAX],
            count: 0,
            queues: [[0; SONGS_MAX]; EPOCHS],
            lengths: [0; EPOCHS],
        };
        assert_eq!(made.count, 0, "no songs yet");
        assert!(made.lengths.iter().all(|l| *l == 0), "empty queues");
        made
    }

    /// Adds `dbmusic` record `position`, playing in the epochs whose bits `epochs` sets; returns
    /// false when the lists are full or it plays in none.
    pub fn add(&mut self, position: u8, epochs: u16) -> bool {
        let epochs = epochs & ((1 << EPOCHS) - 1);
        if epochs == 0 || usize::from(self.count) == SONGS_MAX {
            return false;
        }
        self.songs[usize::from(self.count)] = (position, epochs);
        self.count += 1;
        assert!(usize::from(self.count) <= SONGS_MAX, "within the lists");
        assert_eq!(self.songs[usize::from(self.count) - 1].0, position, "kept");
        true
    }

    /// The songs of `epoch`, in record order, into `into`; returns how many.
    fn of_epoch(&self, epoch: usize, into: &mut [u8; SONGS_MAX]) -> usize {
        assert!(epoch < EPOCHS, "an epoch of the game");
        let mut length = 0;
        for (position, epochs) in &self.songs[..usize::from(self.count)] {
            if epochs >> epoch & 1 == 1 {
                into[length] = *position;
                length += 1;
            }
        }
        assert!(length <= usize::from(self.count), "songs of the list");
        length
    }

    /// Refills `epoch`'s queue: its songs drawn one at a time, at random, without repeats.
    fn refill(&mut self, epoch: usize, random: &mut Random) {
        let mut left = [0u8; SONGS_MAX];
        let mut remaining = self.of_epoch(epoch, &mut left);
        let total = remaining;
        let mut queued = 0;
        while remaining > 0 {
            let at = random.below(u32::try_from(remaining).expect("small")) as usize;
            self.queues[epoch][queued] = left[at];
            queued += 1;
            left.copy_within(at + 1..remaining, at);
            remaining -= 1;
        }
        self.lengths[epoch] = u8::try_from(queued).expect("small");
        assert_eq!(queued, total, "every song of the epoch queued once");
        assert!(queued <= SONGS_MAX, "within the queue");
    }

    /// The next song for a player in `epoch` (0 to 13), or `None` when none plays there.
    pub fn next(&mut self, epoch: u8, random: &mut Random) -> Option<u8> {
        let epoch = usize::from(epoch).min(EPOCHS - 1);
        if self.lengths[epoch] == 0 {
            self.refill(epoch, random);
        }
        let length = self.lengths[epoch];
        if length == 0 {
            return None;
        }
        self.lengths[epoch] = length - 1;
        let song = self.queues[epoch][usize::from(length) - 1];
        assert!(self.songs[..usize::from(self.count)].iter().any(|s| s.0 == song), "a song");
        assert!(self.lengths[epoch] < length, "the queue shrinks");
        Some(song)
    }
}

/// A song's shortest run, in milliseconds (`_DAT_0082c824`, 300,000) **[sure]**.
pub const SONG_MILLISECONDS_MIN: u32 = 300_000;
/// The span a draw adds to it (`_DAT_0082c828`, 120,001); a run of exactly 420,001 is cut to
/// 420,000 **[sure]**.
pub const SONG_MILLISECONDS_SPAN: u32 = 120_001;
const SONG_MILLISECONDS_MAX: u32 = 420_000;
/// How long a falling intensity is held before it is applied (`SetIntensity`, 0052723c).
pub const INTENSITY_HOLD_MILLISECONDS: u32 = 5000;
/// The intensities the draw asks for (`FUN_00503b83`): 1 calm, 2 and 3 busier.
pub const INTENSITY_MAX: u8 = 3;

const _: () = assert!(SONG_MILLISECONDS_MIN + SONG_MILLISECONDS_SPAN == SONG_MILLISECONDS_MAX + 1);

/// The manager's state (+0x40): no song, a song paused (the scenario editor), a song playing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Stopped,
    Paused,
    Playing,
}

/// `EEMusicManager`'s choice of song over time: the playlists, the song playing and how long it
/// has left, and the conductor's intensity with the hold on a falling one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manager {
    playlists: Playlists,
    song: Option<u8>,
    state: State,
    left_milliseconds: u32,
    /// The intensity the conductor plays at (+0x48), the one last asked for (+0x50), and how
    /// long a lower one must still wait (+0x44).
    intensity: u8,
    requested: u8,
    hold_milliseconds: u32,
}

impl Manager {
    /// The manager as its constructor leaves it: no song, intensity 0, the thread's first wait
    /// 600,000 ms long (the game's set-up starts a song at once).
    pub fn new(playlists: Playlists) -> Manager {
        let manager = Manager {
            playlists,
            song: None,
            state: State::Stopped,
            left_milliseconds: 600_000,
            intensity: 0,
            requested: 0,
            hold_milliseconds: 0,
        };
        assert!(manager.song.is_none(), "silent until the first update");
        assert_eq!(manager.state, State::Stopped, "until the set-up starts it");
        manager
    }

    /// The song playing or paused, by `dbmusic` position.
    pub fn song(&self) -> Option<u8> {
        let songs = &self.playlists.songs[..usize::from(self.playlists.count)];
        assert!(self.song.is_none_or(|s| songs.iter().any(|kept| kept.0 == s)), "a listed song");
        assert!(self.state == State::Stopped || self.song.is_some(), "a state with a song");
        self.song
    }

    pub fn state(&self) -> State {
        assert!(self.state == State::Stopped || self.song.is_some(), "a state with a song");
        assert!(self.intensity <= INTENSITY_MAX, "an intensity of the draw's");
        self.state
    }

    /// The intensity the conductor plays at.
    pub fn intensity(&self) -> u8 {
        assert!(self.intensity <= INTENSITY_MAX, "an intensity of the draw's");
        assert!(self.requested <= INTENSITY_MAX, "a request of the draw's");
        self.intensity
    }

    /// A song's run: the minimum plus a draw times the span, as a float, rounded to the
    /// nearest whole millisecond (ties to even, as `fistp` rounds).
    fn run(random: &mut Random) -> u32 {
        let exact = f64::from(random.unit()) * f64::from(SONG_MILLISECONDS_SPAN)
            + f64::from(SONG_MILLISECONDS_MIN);
        #[allow(clippy::cast_possible_truncation, reason = "the original stores a float")]
        let stored = f64::from(exact as f32);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "≤ 420,001")]
        let whole = stored as u32;
        let fraction = stored - f64::from(whole);
        let rounded =
            if fraction > 0.5 || (fraction == 0.5 && whole & 1 == 1) { whole + 1 } else { whole };
        let run =
            if rounded == SONG_MILLISECONDS_MAX + 1 { SONG_MILLISECONDS_MAX } else { rounded };
        assert!(run >= SONG_MILLISECONDS_MIN, "five minutes at least");
        assert!(run <= SONG_MILLISECONDS_MAX, "seven at most");
        run
    }

    /// The draw asks for `level` (`SetIntensity`, 0052723c): a lower one than the conductor's
    /// starts a 5,000 ms hold if none runs; a higher one (or any other than the conductor's)
    /// ends the hold. The request is kept for the thread to apply.
    pub fn set_intensity(&mut self, level: u8) {
        let level = level.min(INTENSITY_MAX);
        if self.hold_milliseconds == 0 {
            if level < self.intensity {
                self.hold_milliseconds = INTENSITY_HOLD_MILLISECONDS;
            }
        } else if level > self.intensity {
            self.hold_milliseconds = 0;
        }
        self.requested = level;
        assert_eq!(self.requested, level, "the request is kept");
        assert!(self.hold_milliseconds <= INTENSITY_HOLD_MILLISECONDS, "a bounded hold");
    }

    /// The thread wakes for the request after `elapsed` milliseconds (its loop counts the hold
    /// down first) and applies it (`DoSetIntensity`, 0052726c) unless a hold still runs and the
    /// request is lower; a playing song's run counts down as well (`EEMusicManager::Update`).
    /// Returns whether the conductor's intensity changed (the original transitions the score).
    pub fn apply_intensity(&mut self, elapsed: u32, epoch: u8, random: &mut Random) -> bool {
        self.hold_milliseconds = self.hold_milliseconds.saturating_sub(elapsed);
        let before = self.intensity;
        if self.hold_milliseconds == 0 || self.intensity < self.requested {
            self.intensity = self.requested;
        }
        if self.state == State::Playing {
            self.count_down(elapsed, epoch, random);
        }
        assert!(self.intensity <= INTENSITY_MAX, "an intensity of the draw's");
        assert!(self.intensity >= before || self.hold_milliseconds == 0, "lowered after a hold");
        self.intensity != before
    }

    /// The editor's pause (`Pause_00527225`): a playing song stops where it is.
    pub fn pause(&mut self) {
        if self.state == State::Playing {
            self.state = State::Paused;
        }
        assert_ne!(self.state, State::Playing, "nothing plays");
        assert!(self.state == State::Stopped || self.song.is_some(), "a paused song is kept");
    }

    /// Music off, or the game's end (`DoStop`, 0052746f): the song is let go.
    pub fn stop(&mut self) {
        self.state = State::Stopped;
        self.song = None;
        assert!(self.song.is_none(), "no song");
        assert_eq!(self.state, State::Stopped, "stopped");
    }

    /// The start event (`StartSong_005272be`): from stopped, the epoch's next song; from
    /// paused, the same one again; either way a fresh run. Returns whether a song plays.
    pub fn start(&mut self, epoch: u8, random: &mut Random) -> bool {
        match self.state {
            State::Playing => return true,
            State::Stopped => self.song = self.playlists.next(epoch, random),
            State::Paused => {}
        }
        if self.song.is_none() {
            self.state = State::Stopped;
            return false;
        }
        self.left_milliseconds = Manager::run(random);
        self.state = State::Playing;
        assert!(self.song.is_some(), "a song plays");
        assert!(self.left_milliseconds >= SONG_MILLISECONDS_MIN, "a new run");
        true
    }

    /// The run's countdown (`EEMusicManager::Update`, 005276c5): once spent, the next song
    /// (`NextSong_005274a4`): the epoch's next, drawn again once if it is the one playing; if
    /// it is still the same, that song plays on. Either way a new run is drawn.
    fn count_down(&mut self, elapsed: u32, epoch: u8, random: &mut Random) {
        assert_eq!(self.state, State::Playing, "only a playing song counts down");
        if elapsed < self.left_milliseconds {
            self.left_milliseconds -= elapsed;
            return;
        }
        let before = self.song;
        let mut next = self.playlists.next(epoch, random);
        if next == before {
            next = self.playlists.next(epoch, random);
        }
        if next.is_some() {
            self.song = next;
        }
        self.left_milliseconds = Manager::run(random);
        assert!(self.left_milliseconds >= SONG_MILLISECONDS_MIN, "a new run");
        assert!(self.song.is_some(), "a song plays on");
    }

    /// One wake of the music thread after `elapsed` milliseconds, for a player in `epoch`: a
    /// stopped or paused manager starts (the set-up's and the editor's start event), a playing
    /// one counts its run down. Returns whether the song changed.
    pub fn update(&mut self, elapsed: u32, epoch: u8, random: &mut Random) -> bool {
        let before = self.song;
        self.hold_milliseconds = self.hold_milliseconds.saturating_sub(elapsed);
        if self.state == State::Playing {
            self.count_down(elapsed, epoch, random);
        } else {
            self.start(epoch, random);
        }
        assert!(self.left_milliseconds <= SONG_MILLISECONDS_MAX, "a song's run at most");
        assert!(self.state != State::Playing || self.song.is_some(), "a song plays");
        self.song != before
    }
}

/// The intensity the draw asks of the music (`FUN_00503b83`, every 250 ms or more while the
/// music is on), from the share of the complex units drawn that are fighting (a current goal
/// of type 2, 3 or 11) and `current`, the conductor's intensity (the manager's `+0x48`, which
/// `DoSetIntensity` 0052726c sets from the request `+0x50` and the constructor leaves 0): none
/// fighting is 1; otherwise, below 2, 2 under half and 3 from half; at 2, the same at 0.65; at
/// 3, always 3; above, 1. So the music climbs to 3 past half the units fighting and stays there
/// while any fight goes on, and from 2 needs 0.65 to climb.
pub fn intensity_of(share: f32, current: u8) -> u8 {
    assert!(share.is_finite(), "a share");
    // Within ±0.0001 (`DAT_0082b140`, `DAT_00827ac0`) the share is taken as none.
    let fighting = !(-0.0001..=0.0001).contains(&share);
    let level = match current {
        0..=2 if fighting => {
            // `DAT_00824ad0` 0.5, `DAT_00825500` 0.65.
            let threshold = if current == 2 { 0.65 } else { 0.5 };
            if threshold <= share { 3 } else { 2 }
        }
        3 if fighting => 3,
        _ => 1,
    };
    assert!((1..=INTENSITY_MAX).contains(&level), "an intensity");
    assert!(fighting || level == 1, "calm without fighting");
    level
}

/// The music thread's stepped fades (`FadeIn_005273fd`, `FadeOut_0052765e`): the conductor's
/// volume moves by a tenth (`DAT_0082c818`) of a third (`DAT_009133dc`, set to 1 / 3 by a
/// static initializer) every 100 ms (`DAT_009133d8`, 0.1 × 1000 by the next), so a fade lasts
/// three seconds per unit of the music volume. Neither runs when the music volume is within
/// 0.0001 of nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fade {
    volume: f32,
    rising: bool,
}

/// The fade's period, in milliseconds.
pub const FADE_STEP_MILLISECONDS: u32 = 100;
/// Steps a fade takes at most: 30 to a volume of 1, the last one partial.
const FADE_STEPS_MAX: u32 = 64;

impl Fade {
    /// A fade in to, or out from, the music `volume` (0 to 1); `None` when the volume is
    /// taken as silence and the original does not fade.
    pub fn new(volume: f32, rising: bool) -> Option<Fade> {
        let audible = !(-0.0001..=0.0001).contains(&volume);
        let fade = audible.then_some(Fade { volume: volume.clamp(0.0, 1.0), rising });
        assert!(fade.is_none_or(|f| f.volume > 0.0), "a fade of an audible volume");
        assert!(volume.is_finite(), "a volume");
        fade
    }

    /// The step's size: `0.1 × (1 / 3)`, as the thread adds it.
    fn step() -> f32 {
        #[allow(clippy::cast_possible_truncation, reason = "the step is a float")]
        let third = (1.0f64 / 3.0) as f32;
        #[allow(clippy::cast_possible_truncation, reason = "the step is a float")]
        let step = (f64::from(0.1f32) * f64::from(third)) as f32;
        assert!(step > 0.03 && step < 0.034, "a thirtieth");
        assert!(third > 0.33, "a third");
        step
    }

    /// The conductor's volume `elapsed` milliseconds into the fade, and whether the fade is
    /// over (its last value set, the volume or silence).
    pub fn at(&self, elapsed: u32) -> (f32, bool) {
        let steps = elapsed / FADE_STEP_MILLISECONDS;
        let step = Fade::step();
        let mut volume = if self.rising { 0.0f32 } else { self.volume };
        for _ in 0..steps.min(FADE_STEPS_MAX) {
            #[allow(clippy::cast_possible_truncation, reason = "the thread keeps a float")]
            let next = if self.rising {
                (f64::from(step) + f64::from(volume)) as f32
            } else {
                (f64::from(volume) - f64::from(step)) as f32
            };
            let over = if self.rising { next >= self.volume } else { next <= 0.0 };
            if over {
                let end = if self.rising { self.volume } else { 0.0 };
                assert!((0.0..=1.0).contains(&end), "a volume");
                return (end, true);
            }
            volume = next;
        }
        assert!((0.0..=self.volume).contains(&volume), "within the fade");
        assert!(steps < FADE_STEPS_MAX, "a fade ends within its steps");
        (volume, false)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Fade, Manager, Playlists, State, intensity_of};
    use crate::random::Random;
    use std::vec::Vec;

    /// An epoch's songs all play once, in a shuffled order, before any repeats; an epoch with
    /// no songs plays none; one seed gives one order.
    #[test]
    fn each_epoch_shuffles_its_songs() {
        let mut lists = Playlists::new();
        assert!(lists.add(1, 0b011) && lists.add(2, 0b001) && lists.add(3, 0b011));
        assert!(!lists.add(4, 0), "a song of no epoch is not kept");
        let mut random = Random::new(7);
        let mut first: Vec<u8> = (0..3).filter_map(|_| lists.next(0, &mut random)).collect();
        let order = first.clone();
        first.sort_unstable();
        assert_eq!(first, [1, 2, 3], "every song once");
        let mut again: Vec<u8> = (0..3).filter_map(|_| lists.next(0, &mut random)).collect();
        again.sort_unstable();
        assert_eq!(again, [1, 2, 3], "then a fresh round");
        let mut second: Vec<u8> = (0..2).filter_map(|_| lists.next(1, &mut random)).collect();
        second.sort_unstable();
        assert_eq!(second, [1, 3], "epoch 1 has two");
        assert_eq!(lists.next(5, &mut random), None, "no songs in epoch 5");
        let mut replay = Playlists::new();
        assert!(replay.add(1, 0b011) && replay.add(2, 0b001) && replay.add(3, 0b011));
        let mut same = Random::new(7);
        let repeated: Vec<u8> = (0..3).filter_map(|_| replay.next(0, &mut same)).collect();
        assert_eq!(repeated, order, "one seed, one order");
    }

    /// The manager starts a song at once, keeps it for its run of five to seven minutes, then
    /// changes to another of the epoch's songs, never the same one twice running when the
    /// epoch has two; an epoch change waits for the run to end.
    #[test]
    fn songs_change_after_their_run() {
        let mut lists = Playlists::new();
        assert!(lists.add(1, 0b01) && lists.add(2, 0b01) && lists.add(3, 0b10));
        let mut manager = Manager::new(lists);
        let mut random = Random::new(3);
        assert!(manager.update(0, 0, &mut random), "the first update starts a song");
        let first = manager.song().unwrap();
        assert!(first == 1 || first == 2, "a song of epoch 0");
        assert!(!manager.update(super::SONG_MILLISECONDS_MIN - 1, 1, &mut random), "playing on");
        assert_eq!(manager.song(), Some(first), "the epoch changed, but the run is not over");
        let mut previous = first;
        for _ in 0..6 {
            assert!(manager.update(super::SONG_MILLISECONDS_MIN * 2, 0, &mut random), "a change");
            let now = manager.song().unwrap();
            assert_ne!(now, previous, "never the same song twice running");
            previous = now;
        }
        assert!(manager.update(u32::MAX, 1, &mut random) && manager.song() == Some(3), "epoch 1");
        assert!(!manager.update(u32::MAX, 1, &mut random), "its only song plays on");
    }

    /// The intensity the draw asks for: 1 with nobody fighting, then 2 or 3 by the share and
    /// the conductor's own intensity (once at 3, any fight keeps it there); the manager raises the conductor's at once but lowers it only once a
    /// 5,000 ms hold has run out, and a rise ends the hold.
    #[test]
    fn intensity_rises_at_once_and_falls_after_a_hold() {
        assert_eq!([intensity_of(0.0, 0), intensity_of(0.3, 0), intensity_of(0.5, 0)], [1, 2, 3]);
        assert_eq!([intensity_of(0.6, 2), intensity_of(0.65, 2), intensity_of(0.01, 3)], [2, 3, 3]);
        assert_eq!(intensity_of(0.9, 4), 1, "an intensity above 3 is calm");
        assert_eq!([intensity_of(0.01, 1), intensity_of(0.4, 3), intensity_of(0.0, 3)], [2, 3, 1]);
        let mut lists = Playlists::new();
        assert!(lists.add(1, 0b1));
        let mut manager = Manager::new(lists);
        let mut random = Random::new(9);
        assert!(manager.update(0, 0, &mut random), "the set-up starts the song");
        manager.set_intensity(3);
        assert!(manager.apply_intensity(250, 0, &mut random), "up at once");
        assert_eq!(manager.intensity(), 3);
        manager.set_intensity(1);
        assert!(!manager.apply_intensity(250, 0, &mut random), "a fall waits");
        for _ in 0..18 {
            manager.set_intensity(1);
            assert!(!manager.apply_intensity(250, 0, &mut random), "still held");
        }
        manager.set_intensity(1);
        assert!(manager.apply_intensity(250, 0, &mut random), "after 5 s it falls");
        assert_eq!(manager.intensity(), 1);
        manager.set_intensity(2);
        assert!(manager.apply_intensity(250, 0, &mut random), "and rises at once again");
    }

    /// The editor's pause keeps the song, and the start event plays the same song again with a
    /// fresh run; music off lets it go, and the next start draws one anew.
    #[test]
    fn pause_resumes_the_same_song() {
        let mut lists = Playlists::new();
        assert!(lists.add(1, 0b1) && lists.add(2, 0b1) && lists.add(3, 0b1));
        let mut manager = Manager::new(lists);
        let mut random = Random::new(4);
        assert!(manager.start(0, &mut random));
        let song = manager.song();
        manager.pause();
        assert_eq!((manager.state(), manager.song()), (State::Paused, song), "kept");
        assert!(!manager.update(1000, 0, &mut random), "the same song again");
        assert_eq!(manager.state(), State::Playing);
        manager.stop();
        assert_eq!((manager.state(), manager.song()), (State::Stopped, None), "let go");
        assert!(manager.update(0, 0, &mut random), "a song anew");
    }

    /// The stepped fades: in from silence by a thirtieth every 100 ms, the last step landing
    /// on the music volume; out the same way down to silence; none at a volume of nothing.
    #[test]
    fn fades_step_every_tenth_of_a_second() {
        let fade = Fade::new(1.0, true).unwrap();
        assert_eq!(fade.at(0), (0.0, false), "from silence");
        assert_eq!(fade.at(99), (0.0, false), "held for 100 ms");
        let (first, over) = fade.at(100);
        assert!(!over && (first - 1.0 / 30.0).abs() < 1.0e-6, "a thirtieth");
        assert!(!fade.at(2900).1, "not yet full at 2.9 s");
        assert_eq!(fade.at(3100), (1.0, true), "and ends at the volume");
        let half = Fade::new(0.5, false).unwrap();
        assert_eq!(half.at(0), (0.5, false), "out from the volume");
        assert!(!half.at(1400).1, "still sounding at 1.4 s");
        assert_eq!(half.at(1600), (0.0, true), "silent by 1.6 s");
        assert!(Fade::new(0.00005, true).is_none(), "no fade at nothing");
    }
}
