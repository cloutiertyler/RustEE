//! The mixer: voices summed into signed 16-bit stereo, and the original's rules for which sound
//! gets a channel when one is asked for (`SESoundManager::PlayAndReturnReferencedNode`,
//! `notes/sound.md` 2), with its categories' priorities, its queue of paused looping sounds and
//! the scavenger that, once a second, clears inaudible sounds and brings paused ones back.
//!
//! The arithmetic is integer throughout: a voice steps through its samples by a 32.32
//! fixed-point increment (the source rate over the output rate), takes the nearest sample,
//! scales it by its left and right scales as Miles works them out from the volume, the pan and
//! the master volume (`Voice::gains`, `notes/sound.md` 2), and adds it to the output, which is
//! clamped. A looping voice starts at a random place in its sound, drawn
//! from the manager's own generator (seeded 1, as `SESoundManager`'s constructor seeds it). One
//! set of calls gives one output, sample for sample.

use crate::Wav;
use crate::random::Random;

/// Voices the mixer can hold, the most channels the option can give: the plug-in's maximum
/// channel count (`SPIMGetMaximumChannelCount`, msm 1000151e), which `InitializeSound_00538360`
/// scales by the option (the mixer's field `+0xb0`). `SPIMActivateMixer` (msm 100011f3) takes it
/// from DirectSound's `GetCaps`, `dwFreeHwMixingAllBuffers` (`DSCAPS + 0x20`), and uses 16 when
/// that is 0 or above 64: 16 wherever DirectSound mixes in software, as it does on every Windows
/// since Vista **[likely: what the driver reports is the machine's]**.
pub const VOICES_MAX: usize = 16;
/// Looping sounds the paused queue holds at most.
pub const PAUSED_MAX: usize = 32;
/// The fewest channels the game sets, whatever the "Max Number Of Sounds" option says
/// (`InitializeSound_00538360`: `max(8, channels × percent)`).
pub const CHANNELS_MIN: u32 = 8;
/// Full volume, and the pan's span either side of centre.
pub const FULL: u32 = 256;
/// A pitch of 1, the sound at its own rate: pitches are fractions of 65,536.
pub const PITCH_ONE: u32 = 1 << 16;
/// The highest pitch a cue may ask, four times the sound's rate.
pub const PITCH_MAX: u32 = PITCH_ONE * 4;
/// A cue with no `dbsounds` position: never counted against an instance limit.
pub const NO_SOUND: u16 = u16::MAX;
/// The categories the game makes its manager with (`InitializeSound_00538360`: 50).
pub const CATEGORIES: u8 = 50;
/// The category the game gives priority 0 (`SetCategoryPriority(0x31, 0)`): the triggers'
/// voices and played sounds and the network's alerts load into it (`EELoadSound` callers).
pub const CATEGORY_URGENT: u8 = 49;
/// Category 49's priority. A smaller value is the more important.
pub const PRIORITY_URGENT: u8 = 0;
/// Every other category's priority: never set, so whatever the heap held, taken as one value
/// above 0 **[likely]**.
pub const PRIORITY_NORMAL: u8 = 1;

/// Miles' pan table (`Mss32.dll` 2114b378, 128 bytes): twice the pan up to 62, then 128, so a
/// side is at its full share from the centre (63 and 64) outward.
#[rustfmt::skip]
const PAN_TABLE: [u8; 128] = [
    0, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30,
    32, 34, 36, 38, 40, 42, 44, 46, 48, 50, 52, 54, 56, 58, 60, 62,
    64, 66, 68, 70, 72, 74, 76, 78, 80, 82, 84, 86, 88, 90, 92, 94,
    96, 98, 100, 102, 104, 106, 108, 110, 112, 114, 116, 118, 120, 122, 124, 128,
    128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128,
    128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128,
    128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128,
    128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128,
];
/// The scale Miles gives a side at full volume and its own side of the pan, and the value at
/// which it is raised to that (21113f70: `cmp 0x7f0; mov 0x7ff`).
const SCALE_FULL: u32 = 0x7ff;
const SCALE_RAISED: u32 = 0x7f0;
/// The scale a sample is divided by after its side's scale multiplies it.
const SCALE_UNIT: i32 = 2048;
const _: () = assert!(PAN_TABLE[62] == 124 && PAN_TABLE[63] == 128 && PAN_TABLE[0] == 0);
const _: () = assert!(128 * 127 / 8 == SCALE_RAISED, "full volume reaches the raise exactly");

const _: () = assert!(CHANNELS_MIN as usize <= VOICES_MAX);
const _: () = assert!(VOICES_MAX <= u8::MAX as usize, "a slot fits a byte");
const _: () = assert!(CATEGORY_URGENT < CATEGORIES);
const _: () = assert!(PRIORITY_URGENT < PRIORITY_NORMAL, "urgent is the more important");

/// How a sound is asked to play: which `dbsounds` record it is (for its instance limit), its
/// volume (0 to [`FULL`]), its pan (−[`FULL`] left to [`FULL`] right), its pitch (a fraction
/// of [`PITCH_ONE`]: the rate the sound is stepped through, as `SESoundManager::Play`'s pitch
/// argument scales it), whether it loops, and its category (`dbsounds` `sound_type`) with that
/// category's priority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cue {
    pub sound: u16,
    /// `dbsounds` `instance_count_max`: how many of this sound may play at once; 0 refuses.
    pub instances_max: u8,
    pub volume: u32,
    pub pan: i32,
    pub pitch: u32,
    pub looping: bool,
    pub category: u8,
    pub priority: u8,
}

impl Cue {
    /// A centred, one-shot cue of no particular record at `volume`, in category 0.
    pub fn plain(volume: u32) -> Cue {
        let cue = Cue {
            sound: NO_SOUND,
            instances_max: u8::MAX,
            volume,
            pan: 0,
            pitch: PITCH_ONE,
            looping: false,
            category: 0,
            priority: PRIORITY_NORMAL,
        };
        assert_eq!(cue.pan, 0, "centred");
        assert_eq!(cue.sound, NO_SOUND, "of no record");
        cue
    }

    /// A centred one-shot at `volume` in the urgent category, as `EELoadSound` plays the
    /// triggers' voices and sounds.
    pub fn urgent(volume: u32) -> Cue {
        let cue =
            Cue { category: CATEGORY_URGENT, priority: PRIORITY_URGENT, ..Cue::plain(volume) };
        assert_eq!(cue.priority, PRIORITY_URGENT, "the most important");
        assert!(!cue.looping, "a one-shot");
        cue
    }
}

/// A started sound, to change or stop it later; stale once it has ended or been stopped. A
/// looping sound paused for want of a channel keeps its handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handle {
    serial: u32,
}

/// One sound playing or paused: its samples and frame count, where it is (32.32 fixed point,
/// in source frames), its step per output frame, its cue, and its serial.
#[derive(Clone, Copy, Debug)]
struct Voice<'a> {
    wav: Wav<'a>,
    frames: u32,
    position: u64,
    step: u64,
    cue: Cue,
    serial: u32,
}

impl Voice<'_> {
    /// The left and right scales Miles gives the voice under the master volume `master`, each
    /// 0 to [`SCALE_FULL`] (`Mss32.dll` 21113f70, which `AIL_set_sample_volume`,
    /// `AIL_set_sample_pan` and the master volume run): the plug-in's volume and pan, 0 to 127
    /// (`SPIMSetSampleVolume`: `round(127 × volume)`; `SPIMSetSamplePan`: `round((pan + 1) ×
    /// 127 × 0.5)`; `SPIMSetVolume` the master the same way), the volume times the master over
    /// 127, truncated, then each side that times [`PAN_TABLE`] (the right's at the pan, the
    /// left's at 127 less it) over 8, 2032 raised to 2047. So the near side keeps the volume and
    /// the far side falls linearly, reaching it at the centre. **[port]** The port's volume and
    /// pan are already fractions of 256, so each is rounded to Miles' 127 steps from there.
    fn gains(&self, master: u32) -> (i32, i32) {
        let to_127 = |value: u32, span: u32| (value * 127 + span / 2) / span;
        let volume = to_127(self.cue.volume.min(FULL), FULL);
        let master = to_127(master.min(FULL), FULL);
        let pan = to_127(u32::try_from(self.cue.pan + 256).expect("within the span"), 2 * FULL);
        let level = (master * volume / 127).min(127);
        let scale = |table: u8| {
            let scaled = u32::from(table) * level / 8;
            if scaled >= SCALE_RAISED { SCALE_FULL } else { scaled }
        };
        let step = |at: u32| usize::from(u8::try_from(at).expect("one of 128 steps"));
        let right = scale(PAN_TABLE[step(pan)]);
        let left = scale(PAN_TABLE[step(127 - pan)]);
        assert!(volume <= 127 && pan <= 127, "Miles' steps");
        assert!(left == right || self.cue.pan != 0, "centred is even");
        let as_gain = |s: u32| i32::try_from(s).expect("at most 2047");
        (as_gain(left), as_gain(right))
    }

    /// Output frames left before the voice reaches its sound's end (a looping voice: the end
    /// of this time through).
    fn frames_left(&self) -> u64 {
        let end = u64::from(self.frames) << 32;
        let left = end.saturating_sub(self.position).div_ceil(self.step);
        assert!(self.step > 0, "a voice moves");
        assert!(left <= end, "no more than the whole sound");
        left
    }

    /// Below a hundredth of full (`_DAT_1009650c`, 0.01): what the scavenger clears or pauses.
    fn inaudible(&self) -> bool {
        let quiet = self.cue.volume * 100 < FULL;
        assert!(self.cue.volume <= FULL, "a volume within full");
        assert!(!quiet || self.cue.volume <= 2, "a hundredth of 256 is under 3");
        quiet
    }
}

/// Mixes voices into signed 16-bit stereo at one output rate, with at most `channels` playing
/// and the looping sounds that lost or never had a channel waiting in the paused queue.
#[derive(Debug)]
pub struct Mixer<'a> {
    rate: u32,
    channels: u32,
    serial: u32,
    master: u32,
    random: Random,
    /// Output frames until the scavenger's next pass: it waits a second between passes.
    until_scavenge: u32,
    voices: [Option<Voice<'a>>; VOICES_MAX],
    /// Paused looping sounds, least important first; among equals, the newest first.
    paused: [Option<Voice<'a>>; PAUSED_MAX],
}

impl<'a> Mixer<'a> {
    pub fn new(rate: u32) -> Mixer<'a> {
        assert!(rate > 0, "an output rate");
        let channels = u32::try_from(VOICES_MAX).expect("small");
        let mixer = Mixer {
            rate,
            channels,
            serial: 0,
            master: FULL,
            random: Random::new(1),
            until_scavenge: rate,
            voices: [None; VOICES_MAX],
            paused: [None; PAUSED_MAX],
        };
        assert!(mixer.voices.iter().all(Option::is_none));
        assert_eq!(mixer.channels(), channels, "every voice a channel at first");
        mixer
    }

    /// The "Max Number Of Sounds (percent)" option: the channels become the voices times
    /// `percent` / 100, rounded, at least [`CHANNELS_MIN`]. As `SESoundManager::SetMaxChannels`
    /// (1005c43c) does, every channel is emptied: one-shots end and looping sounds go to the
    /// paused queue, to come back when the scavenger finds them a channel. Returns the channels.
    pub fn set_channels_percent(&mut self, percent: u32) -> u32 {
        let voices = u32::try_from(VOICES_MAX).expect("small");
        let scaled = (voices * percent.min(100) + 50) / 100;
        self.channels = scaled.clamp(CHANNELS_MIN, voices);
        for slot in 0..VOICES_MAX {
            if self.voices[slot].is_some_and(|v| v.cue.looping) {
                self.pause(slot);
            }
            self.voices[slot] = None;
        }
        assert!((CHANNELS_MIN..=voices).contains(&self.channels), "within the limits");
        assert_eq!(self.playing(), 0, "a new channel count starts silent");
        self.channels
    }

    /// Channels sounds may use now.
    pub fn channels(&self) -> u32 {
        assert!(self.channels >= CHANNELS_MIN, "at least the minimum");
        assert!(self.channels as usize <= VOICES_MAX, "no more than the voices");
        self.channels
    }

    /// The master volume (`SESoundManager::SetMasterVolume`, the sound volume option): every
    /// voice's gains are scaled by it, without changing the volumes the channel rules compare.
    pub fn set_master(&mut self, volume: u32) {
        self.master = volume.min(FULL);
        assert!(self.master <= FULL, "within full");
        assert!(volume > FULL || self.master == volume, "kept");
    }

    /// Starts `wav` centred at `volume` (0 to 256); returns whether it got a channel.
    pub fn play(&mut self, wav: Wav<'a>, volume: u32) -> bool {
        let started = self.start(wav, Cue::plain(volume.min(FULL)));
        assert!(started.is_none() || self.playing() > 0, "a started one-shot plays");
        assert!(self.playing() <= VOICES_MAX);
        started.is_some()
    }

    /// The 32.32 step through `wav` per output frame at `pitch` (a fraction of
    /// [`PITCH_ONE`]): the sound's rate over the output's, scaled by the pitch.
    fn step_for(&self, wav: &Wav<'_>, pitch: u32) -> u64 {
        let base = (u64::from(wav.rate) << 32) / u64::from(self.rate);
        let step = ((base * u64::from(pitch)) >> 16).max(1);
        assert!(pitch <= PITCH_MAX, "a pitch the mixer steps");
        assert!(step > 0, "a voice moves");
        assert!(self.rate > 0, "an output rate");
        step
    }

    /// Starts `wav` as `cue` asks, by the original's rules (`PlayAndReturnReferencedNode`). A
    /// silent one-shot, a record allowed no instances or a category the game has not made is
    /// refused. Below the record's and the category's limits it takes a free channel, else a
    /// less important sound's (`DumpLowerPrioritySample`). At the category's limit a one-shot
    /// replaces the category's sound ending soonest (`ReplaceCategoryInstance`); at the record's
    /// limit, its own nearly silent one-shot (`ReplaceNonLoopingInstance`). A looping sound
    /// that finds no channel waits in the paused queue, and its handle is good meanwhile.
    pub fn start(&mut self, wav: Wav<'a>, cue: Cue) -> Option<Handle> {
        assert!(cue.volume <= FULL, "a volume is a fraction of FULL");
        assert!(cue.pan.unsigned_abs() <= FULL, "a pan within the span");
        assert!(cue.pitch <= PITCH_MAX, "a pitch the mixer steps");
        let frames = wav.frames();
        let silent = cue.volume == 0 && !cue.looping;
        let still = cue.pitch == 0;
        if cue.instances_max == 0 || frames == 0 || silent || still || cue.category >= CATEGORIES {
            return None;
        }
        let step = self.step_for(&wav, cue.pitch);
        self.serial = self.serial.wrapping_add(1);
        let voice = Voice { wav, frames, position: 0, step, cue, serial: self.serial };
        let record_full = cue.sound != NO_SOUND && self.instances(cue.sound) >= cue.instances_max;
        let category_full = self.in_category(cue.category) >= self.channels;
        let slot = if !record_full && !category_full {
            self.free().or_else(|| self.lower_priority(&voice))
        } else if cue.looping {
            None
        } else if record_full {
            self.quietest(cue.sound)
        } else {
            self.replace_in_category(&voice)
        };
        let handle = Handle { serial: voice.serial };
        match slot {
            Some(slot) => self.place(slot, voice),
            None if cue.looping => self.enqueue(voice),
            None => return None,
        }
        assert!(self.active(handle) || cue.looping, "a started one-shot plays");
        Some(handle).filter(|h| self.active(*h))
    }

    /// Puts `voice` in channel `slot`, a looping one at a random place in its sound
    /// (`GetRandomOffset`: the generator's draw times the sound's length).
    fn place(&mut self, slot: usize, mut voice: Voice<'a>) {
        assert!(slot < self.channels as usize, "only the channels play");
        assert!(self.voices[slot].is_none(), "an empty channel");
        if voice.cue.looping {
            #[allow(clippy::cast_precision_loss, reason = "a share of a length")]
            let length = voice.frames as f32;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0..=len")]
            let offset = (self.random.unit() * length + 0.5) as u32;
            voice.position = u64::from(offset % voice.frames) << 32;
        }
        self.voices[slot] = Some(voice);
    }

    /// Voices and paused sounds of record `sound` (`GetNumberOfInstances` counts both).
    fn instances(&self, sound: u16) -> u8 {
        let of = |v: &&Voice<'_>| v.cue.sound == sound;
        let count = self.voices.iter().flatten().filter(of).count()
            + self.paused.iter().flatten().filter(of).count();
        assert!(count <= VOICES_MAX + PAUSED_MAX);
        assert_ne!(sound, NO_SOUND, "only records are counted");
        u8::try_from(count).expect("the voices and the queue fit")
    }

    /// Voices and paused sounds of `category`: every category may fill every channel
    /// (`SetCategoryPercentage(i, 1.0)`), and paused sounds still count against it.
    fn in_category(&self, category: u8) -> u32 {
        let of = |v: &&Voice<'_>| v.cue.category == category;
        let count = self.voices.iter().flatten().filter(of).count()
            + self.paused.iter().flatten().filter(of).count();
        assert!(count <= VOICES_MAX + PAUSED_MAX);
        assert!(category < CATEGORIES, "a category the game made");
        u32::try_from(count).expect("small")
    }

    /// `ReplaceNonLoopingInstance` (1005ba08): record `sound`'s one-shot voice of the lowest
    /// volume under a hundredth of full, freed for the new instance.
    fn quietest(&mut self, sound: u16) -> Option<usize> {
        let quiet = |v: &Voice<'_>| v.cue.sound == sound && !v.cue.looping && v.inaudible();
        let found = (0..self.channels as usize)
            .filter(|&s| self.voices[s].as_ref().is_some_and(quiet))
            .min_by_key(|&s| self.voices[s].map_or(u32::MAX, |v| v.cue.volume));
        if let Some(slot) = found {
            self.voices[slot] = None;
        }
        assert!(found.is_none_or(|s| self.voices[s].is_none()), "the slot is freed");
        assert!(found.is_none_or(|s| s < self.channels as usize), "within the channels");
        found
    }

    /// `GetFreeChannel` (1005aa1f): the first channel with no voice.
    fn free(&self) -> Option<usize> {
        let found = (0..self.channels as usize).find(|&s| self.voices[s].is_none());
        assert!(found.is_none_or(|s| s < VOICES_MAX), "a voice slot");
        assert!(found.is_some() || self.playing() >= self.channels as usize, "full when none");
        found
    }

    /// The channel `DumpLowerPrioritySample` (1005a7e9) would pick among voices whose priority
    /// `keep` accepts: the one-shot with the fewest frames left, else the first looping voice.
    /// Returns the channel, its frames left (`u64::MAX` for a looping one) and whether it loops.
    fn candidate(&self, keep: impl Fn(u8) -> bool) -> Option<(u64, usize, bool)> {
        let mut found: Option<(u64, usize, bool)> = None;
        for slot in 0..self.channels as usize {
            let Some(voice) = self.voices[slot].filter(|v| keep(v.cue.priority)) else { continue };
            if !voice.cue.looping {
                let left = voice.frames_left();
                if found.is_none_or(|(best, _, _)| left < best) {
                    found = Some((left, slot, false));
                }
            } else if found.is_none() {
                found = Some((u64::MAX, slot, true));
            }
        }
        assert!(found.is_none_or(|(_, s, _)| s < self.channels as usize), "a channel");
        assert!(found.is_none_or(|(l, _, looping)| looping == (l == u64::MAX)), "loops last");
        found
    }

    /// `DumpLowerPrioritySample` (1005a7e9): a less important voice's channel (a one-shot's,
    /// or a looping one's, which is paused); else, among voices as important, a looping one's
    /// (paused), or a one-shot's if it ends before a new one-shot would.
    fn lower_priority(&mut self, new: &Voice<'_>) -> Option<usize> {
        let priority = new.cue.priority;
        let chosen = if let Some((_, slot, looping)) = self.candidate(|p| p > priority) {
            Some((slot, looping))
        } else {
            let length = (u64::from(new.frames) << 32).div_ceil(new.step);
            self.candidate(|p| p == priority)
                .filter(|(left, _, looping)| *looping || (!new.cue.looping && *left < length))
                .map(|(_, slot, looping)| (slot, looping))
        };
        let (slot, looping) = chosen?;
        if looping {
            self.pause(slot);
        }
        self.voices[slot] = None;
        assert!(self.voices[slot].is_none(), "the channel is freed");
        assert!(slot < self.channels as usize, "within the channels");
        Some(slot)
    }

    /// `ReplaceCategoryInstance` (1005b92f), when the category holds every channel: among the
    /// category's voices (only the new sound's own record's once one is met), the one ending
    /// soonest. A looping one of another record is paused for it; one of the same record keeps
    /// its channel and the new sound is refused.
    fn replace_in_category(&mut self, new: &Voice<'_>) -> Option<usize> {
        let (mut chosen, mut own_seen): (Option<usize>, bool) = (None, false);
        for slot in 0..self.channels as usize {
            let Some(voice) = self.voices[slot] else { continue };
            if voice.cue.sound == new.cue.sound {
                own_seen = true;
            } else if own_seen || voice.cue.category != new.cue.category {
                continue;
            }
            let left = |s: usize| self.voices[s].map_or(u64::MAX, |v| v.frames_left());
            if chosen.is_none_or(|best| voice.frames_left() < left(best)) {
                chosen = Some(slot);
            }
        }
        let slot = chosen?;
        let voice = self.voices[slot].expect("a chosen voice");
        if voice.cue.looping && voice.cue.sound == new.cue.sound {
            return None;
        }
        if voice.cue.looping {
            self.pause(slot);
        }
        self.voices[slot] = None;
        assert!(self.voices[slot].is_none(), "the channel is freed");
        assert!(slot < self.channels as usize, "within the channels");
        Some(slot)
    }

    /// `AddInstanceToPausedQueue`: the looping voice in `slot` leaves its channel for the queue.
    fn pause(&mut self, slot: usize) {
        let voice = self.voices[slot].take().expect("a voice to pause");
        assert!(voice.cue.looping, "only looping sounds are paused");
        self.enqueue(voice);
        assert!(self.voices[slot].is_none(), "the channel is free");
    }

    /// `AddPrioritizedNodeToPausedQueue` (1005a647): before the first entry whose priority is
    /// as important or less, so the queue runs from least to most important and, among
    /// equals, from newest to oldest. A full queue drops the sound.
    fn enqueue(&mut self, voice: Voice<'a>) {
        let count = self.paused.iter().take_while(|p| p.is_some()).count();
        assert!(self.paused[count..].iter().all(Option::is_none), "the queue is packed");
        if count == PAUSED_MAX {
            return;
        }
        let at = (0..count)
            .find(|&i| self.paused[i].is_some_and(|p| p.cue.priority <= voice.cue.priority))
            .unwrap_or(count);
        self.paused.copy_within(at..count, at + 1);
        self.paused[at] = Some(voice);
        assert!(self.paused[at].is_some(), "queued");
    }

    /// The scavenger's pass (`Scavenger`, 1005ba83), once a second: inaudible one-shots are
    /// cleared and inaudible looping voices paused; then the paused sounds loud enough, most
    /// important first, take the free channels (the last free first), at a random place.
    fn scavenge(&mut self) {
        let mut free = [0usize; VOICES_MAX];
        let mut count = 0;
        for slot in 0..self.channels as usize {
            if let Some(voice) = self.voices[slot].filter(Voice::inaudible) {
                if voice.cue.looping {
                    self.pause(slot);
                }
                self.voices[slot] = None;
            }
            if self.voices[slot].is_none() {
                free[count] = slot;
                count += 1;
            }
        }
        for index in (0..PAUSED_MAX).rev() {
            if count == 0 {
                break;
            }
            let Some(voice) = self.paused[index] else { continue };
            if voice.cue.volume * 100 <= FULL {
                continue;
            }
            self.paused.copy_within(index + 1.., index);
            self.paused[PAUSED_MAX - 1] = None;
            count -= 1;
            self.place(free[count], Voice { position: 0, ..voice });
        }
        assert!(count <= self.channels as usize, "free channels are channels");
        assert!(self.playing() <= self.channels as usize, "only the channels play");
    }

    /// The voice `handle` names, in a channel or paused.
    fn voice_mut(&mut self, handle: Handle) -> Option<&mut Voice<'a>> {
        let named = |v: &&mut Option<Voice<'a>>| v.is_some_and(|v| v.serial == handle.serial);
        let found = self.voices.iter_mut().chain(self.paused.iter_mut()).find(named);
        let voice = found.and_then(Option::as_mut);
        assert!(voice.as_ref().is_none_or(|v| v.serial == handle.serial), "the same voice");
        voice
    }

    /// Whether the sound `handle` names is still playing or waiting in the paused queue.
    pub fn active(&self, handle: Handle) -> bool {
        let named = |v: &Voice<'_>| v.serial == handle.serial;
        let playing = self.voices.iter().flatten().any(named);
        let active = playing || self.paused.iter().flatten().any(named);
        assert!(!playing || self.playing() > 0, "a playing voice plays");
        active
    }

    /// Whether the sound `handle` names has a channel now (it is not paused).
    pub fn sounding(&self, handle: Handle) -> bool {
        let sounding = self.voices.iter().flatten().any(|v| v.serial == handle.serial);
        assert!(!sounding || self.active(handle), "a sounding voice is active");
        assert!(!sounding || self.playing() > 0, "and plays");
        sounding
    }

    /// Changes a sound's volume and pan, playing or paused; returns whether it was still there.
    pub fn set(&mut self, handle: Handle, volume: u32, pan: i32) -> bool {
        assert!(volume <= FULL, "a volume is a fraction of FULL");
        assert!(pan.unsigned_abs() <= FULL, "a pan within the span");
        let Some(voice) = self.voice_mut(handle) else { return false };
        voice.cue.volume = volume;
        voice.cue.pan = pan;
        true
    }

    /// Changes a sound's pitch, playing or paused, from where it stands
    /// (`SESoundManager::SetSoundParameters`' last argument); returns whether it was still there.
    pub fn set_pitch(&mut self, handle: Handle, pitch: u32) -> bool {
        assert!(pitch > 0, "a sound moves on");
        assert!(pitch <= PITCH_MAX, "a pitch the mixer steps");
        let Some(wav) = self.voice_mut(handle).map(|v| v.wav) else { return false };
        let step = self.step_for(&wav, pitch);
        if let Some(voice) = self.voice_mut(handle) {
            (voice.cue.pitch, voice.step) = (pitch, step);
        }
        true
    }

    /// Stops a sound, playing or paused; returns whether it was there.
    pub fn stop(&mut self, handle: Handle) -> bool {
        let (found, sounded) = (self.active(handle), self.sounding(handle));
        for voice in &mut self.voices {
            if voice.is_some_and(|v| v.serial == handle.serial) {
                *voice = None;
            }
        }
        if let Some(index) =
            self.paused.iter().position(|p| p.is_some_and(|v| v.serial == handle.serial))
        {
            self.paused.copy_within(index + 1.., index);
            self.paused[PAUSED_MAX - 1] = None;
        }
        assert!(!self.active(handle), "stopped");
        assert!(self.playing() < VOICES_MAX || !sounded, "a channel was freed");
        found
    }

    /// Stops every sound that is not looping, playing now: `SESoundManager::StopAllOneShotSounds`
    /// (1005cc9e) stops each sound of the one-shot list. The looping sounds, playing or paused,
    /// go on. Returns how many it stopped.
    pub fn stop_one_shots(&mut self) -> usize {
        let before = self.playing();
        for voice in &mut self.voices {
            if voice.is_some_and(|v| !v.cue.looping) {
                *voice = None;
            }
        }
        let stopped = before - self.playing();
        assert!(self.voices.iter().flatten().all(|v| v.cue.looping), "only loops are left");
        assert!(self.paused.iter().flatten().all(|v| v.cue.looping), "the queue holds loops");
        stopped
    }

    /// Voices playing now (paused sounds not counted).
    pub fn playing(&self) -> usize {
        let count = self.voices.iter().filter(|v| v.is_some()).count();
        assert!(count <= VOICES_MAX);
        assert!(self.rate > 0, "an output rate");
        count
    }

    /// Looping sounds waiting in the paused queue.
    pub fn paused(&self) -> usize {
        let count = self.paused.iter().filter(|v| v.is_some()).count();
        assert!(count <= PAUSED_MAX);
        assert!(self.paused[count..].iter().all(Option::is_none), "the queue is packed");
        count
    }

    /// Fills `out` (interleaved left and right) with the next frames, every voice summed and
    /// clamped; one-shot voices that end are freed, looping ones start over; the scavenger
    /// passes each second of output.
    pub fn mix(&mut self, out: &mut [i16]) {
        assert_eq!(out.len() % 2, 0, "whole stereo frames");
        let mut rest = out;
        while !rest.is_empty() {
            let frames = (rest.len() / 2).min(self.until_scavenge as usize);
            let (now, later) = rest.split_at_mut(frames * 2);
            self.mix_frames(now);
            self.until_scavenge -= u32::try_from(frames).expect("at most a second");
            if self.until_scavenge == 0 {
                self.scavenge();
                self.until_scavenge = self.rate;
            }
            rest = later;
        }
        assert!(self.until_scavenge > 0, "the next pass is ahead");
        assert!(self.playing() <= VOICES_MAX);
    }

    /// Mixes `out`'s frames with no scavenger pass among them. Each voice's sample is scaled by
    /// its side's Miles scale ([`Voice::gains`], the master volume in it) over 2048 **[port: the
    /// arithmetic of Miles' own mixing loop is not read]**, and the sum clamped to 16 bits.
    fn mix_frames(&mut self, out: &mut [i16]) {
        let master = self.master;
        let gains: [(i32, i32); VOICES_MAX] =
            core::array::from_fn(|slot| self.voices[slot].map_or((0, 0), |v| v.gains(master)));
        for frame in out.chunks_exact_mut(2) {
            let (mut left, mut right) = (0i32, 0i32);
            for (slot, &(gain_left, gain_right)) in self.voices.iter_mut().zip(&gains) {
                let Some(voice) = slot else { continue };
                let end = u64::from(voice.frames) << 32;
                if voice.position >= end && voice.cue.looping {
                    voice.position %= end;
                } else if voice.position >= end {
                    *slot = None;
                    continue;
                }
                let at = u32::try_from(voice.position >> 32).expect("inside the sound");
                let (sample_left, sample_right) = voice.wav.sample_pair(at);
                left += i32::from(sample_left) * gain_left / SCALE_UNIT;
                right += i32::from(sample_right) * gain_right / SCALE_UNIT;
                voice.position += voice.step;
            }
            let clamp = |v: i32| {
                i16::try_from(v.clamp(i32::from(i16::MIN), i32::from(i16::MAX))).expect("clamped")
            };
            frame[0] = clamp(left);
            frame[1] = clamp(right);
        }
        assert!(self.master <= FULL, "a master volume within full");
        assert!(gains.iter().all(|g| g.0 <= SCALE_UNIT && g.1 <= SCALE_UNIT), "scales in range");
    }
}
