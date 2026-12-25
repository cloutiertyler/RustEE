//! Sound: the game's effects as WAV files (`game/data/sounds`: every one is PCM, mono, 22,050
//! Hz, 8-bit), a mixer that plays several at once into signed 16-bit stereo for the platform's
//! output with the original's channel rules, and the rules for what plays: where a sound in the
//! world is heard ([`placement`]), which of a unit's sounds an event plays ([`cue`]), the
//! ambient beds and calls ([`ambient`]) and the music's playlists ([`music`]); and the in-game
//! music, DirectMusic songs composed from their styles ([`performance`]) and played by a DLS
//! synthesizer ([`synth`]). The notes are in
//! `notes/sound.md`.
//!
//! Sound is presentation: it reads what the simulation did and never feeds back into it.
//!
//! # Modules
//!
//! The crate root reads WAV files ([`Wav`]) and re-exports the mixer ([`Mixer`]).
//!
//! - `ambient`: ambient beds and calls, chosen from the time of day and what is on screen.
//! - `cue`: which of a unit class's sounds an event plays.
//! - `dls`: DLS level 1 instrument collections (`.dls`): instruments, regions, articulation,
//!   waves.
//! - `mixer`: voices summed into 16-bit stereo, and the channel rules (private).
//! - `mp3`: MPEG-1 Layer III audio decoded, with no allocation (the voices and the menus' music).
//! - `mp3::tables`: its Huffman code tables and synthesis window (Annex B of the standard).
//! - `music`: the in-game music's playlists per epoch.
//! - `performance`: a song played: the style composer over a segment, into the synthesizer.
//! - `placement`: a world sound's volume and pan from where it lands on the screen.
//! - `random`: the sound managers' own generator, separate from the simulation's.
//! - `reverb`: a song's reverb from its `dbmusic` values: damped combs and all-passes.
//! - `riff`: RIFF chunks, as DirectMusic's files are made of them.
//! - `segment`: DirectMusic segments (`.sgt`) and bands: tempo, signature, chord, groove, band.
//! - `style`: DirectMusic styles (`.sty`): patterns, parts, notes, curves, music values.
//! - `synth`: the DLS wavetable synthesizer.

#![no_std]

pub mod ambient;
pub mod cue;
pub mod dls;
mod mixer;
pub mod mp3;
pub mod music;
pub mod performance;
pub mod placement;
pub mod random;
pub mod reverb;
pub mod riff;
pub mod segment;
pub mod style;
pub mod synth;

pub use mixer::{
    CATEGORIES, CATEGORY_URGENT, CHANNELS_MIN, Cue, FULL, Handle, Mixer, NO_SOUND, PAUSED_MAX,
    PITCH_MAX, PITCH_ONE, PRIORITY_NORMAL, PRIORITY_URGENT, VOICES_MAX,
};

/// Errors reading a WAV file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WavError {
    NotRiff,
    Truncated,
    /// A format other than uncompressed PCM at 8 or 16 bits, one or two channels.
    Unsupported,
    NoData,
}

/// A WAV file's samples, borrowed from its bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wav<'a> {
    pub rate: u32,
    pub channels: u16,
    pub bits: u16,
    pub data: &'a [u8],
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16, WavError> {
    let pair = bytes.get(at..at + 2).ok_or(WavError::Truncated)?;
    assert_eq!(pair.len(), 2);
    assert!(at + 2 <= bytes.len(), "read inside the file");
    Ok(u16::from_le_bytes([pair[0], pair[1]]))
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, WavError> {
    let quad = bytes.get(at..at + 4).ok_or(WavError::Truncated)?;
    assert_eq!(quad.len(), 4);
    assert!(at + 4 <= bytes.len(), "read inside the file");
    Ok(u32::from_le_bytes([quad[0], quad[1], quad[2], quad[3]]))
}

/// The highest sample rate accepted: DirectSound's own limit, far above the game's 44,100.
/// A rate beyond it is refused here so the mixer's fixed-point step cannot overflow.
pub const RATE_MAX: u32 = 200_000;

/// Chunks a WAV file may have before its data, a bound on the walk.
const CHUNKS_MAX: u32 = 64;

impl<'a> Wav<'a> {
    /// Reads a RIFF WAVE file: its `fmt ` chunk and its `data` chunk.
    pub fn parse(bytes: &'a [u8]) -> Result<Wav<'a>, WavError> {
        if bytes.get(0..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
            return Err(WavError::NotRiff);
        }
        let (mut at, mut format) = (12usize, None);
        for _ in 0..CHUNKS_MAX {
            let Some(tag) = bytes.get(at..at + 4) else { break };
            let size = u32_at(bytes, at + 4)? as usize;
            let body = at + 8;
            if tag == b"fmt " {
                let (kind, channels) = (u16_at(bytes, body)?, u16_at(bytes, body + 2)?);
                let (rate, bits) = (u32_at(bytes, body + 4)?, u16_at(bytes, body + 14)?);
                let supported =
                    kind == 1 && (1..=2).contains(&channels) && (bits == 8 || bits == 16);
                if !supported || rate == 0 || rate > RATE_MAX {
                    return Err(WavError::Unsupported);
                }
                format = Some((rate, channels, bits));
            } else if tag == b"data" {
                let (rate, channels, bits) = format.ok_or(WavError::Unsupported)?;
                let end = body.saturating_add(size).min(bytes.len());
                let wav = Wav { rate, channels, bits, data: &bytes[body.min(end)..end] };
                assert!(wav.data.len() <= size, "no more than the chunk says");
                return Ok(wav);
            }
            // Chunks are padded to even sizes.
            at = body.saturating_add(size).saturating_add(size & 1);
        }
        assert!(at >= 12, "walked forward");
        Err(WavError::NoData)
    }

    /// The number of frames (one sample per channel each).
    pub fn frames(&self) -> u32 {
        let width = u32::from(self.channels) * u32::from(self.bits / 8);
        assert!(width >= 1, "a parsed format has a width");
        let frames = u32::try_from(self.data.len()).unwrap_or(u32::MAX) / width;
        assert!(u64::from(frames) * u64::from(width) <= self.data.len() as u64, "whole frames");
        frames
    }

    /// Frame `frame`'s sample, the channels averaged, as a signed 16-bit value.
    pub fn sample(&self, frame: u32) -> i16 {
        let width = usize::from(self.channels) * usize::from(self.bits / 8);
        assert!(width >= 1, "a parsed format has a width");
        let at = frame as usize * width;
        let one = |offset: usize| -> i32 {
            match self.bits {
                8 => (i32::from(self.data.get(at + offset).copied().unwrap_or(128)) - 128) << 8,
                _ => {
                    let low = self.data.get(at + offset).copied().unwrap_or(0);
                    let high = self.data.get(at + offset + 1).copied().unwrap_or(0);
                    i32::from(i16::from_le_bytes([low, high]))
                }
            }
        };
        let step = usize::from(self.bits / 8);
        let sum: i32 = (0..usize::from(self.channels)).map(|c| one(c * step)).sum();
        let value = sum / i32::from(self.channels);
        assert!((i32::from(i16::MIN)..=i32::from(i16::MAX)).contains(&value), "a 16-bit sample");
        i16::try_from(value).expect("in range")
    }

    /// Frame `frame`'s left and right samples: a mono file's one sample on both sides, a
    /// stereo file's two as they are, so music decoded in stereo keeps its sides.
    pub fn sample_pair(&self, frame: u32) -> (i16, i16) {
        if self.channels == 1 {
            let sample = self.sample(frame);
            return (sample, sample);
        }
        let width = 2 * usize::from(self.bits / 8);
        let at = frame as usize * width;
        let side = |offset: usize| -> i16 {
            if self.bits == 8 {
                let byte = self.data.get(at + offset).copied().unwrap_or(128);
                i16::try_from((i32::from(byte) - 128) << 8).expect("8 bits widened")
            } else {
                let low = self.data.get(at + offset).copied().unwrap_or(0);
                let high = self.data.get(at + offset + 1).copied().unwrap_or(0);
                i16::from_le_bytes([low, high])
            }
        };
        let pair = (side(0), side(width / 2));
        assert_eq!(self.channels, 2, "a stereo file");
        assert!(width == 2 || width == 4, "two sides of 8 or 16 bits");
        pair
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{Mixer, Wav, WavError};

    /// A minimal 8-bit mono WAV of `samples` at `rate`, in `buffer`; returns its length.
    pub(crate) fn wav(samples: &[u8], rate: u32, buffer: &mut [u8]) -> usize {
        let data = samples.len();
        let mut put = |at: usize, bytes: &[u8]| buffer[at..at + bytes.len()].copy_from_slice(bytes);
        put(0, b"RIFF");
        put(4, &u32::try_from(36 + data).unwrap().to_le_bytes());
        put(8, b"WAVEfmt ");
        put(16, &16u32.to_le_bytes());
        put(20, &1u16.to_le_bytes());
        put(22, &1u16.to_le_bytes());
        put(24, &rate.to_le_bytes());
        put(28, &rate.to_le_bytes());
        put(32, &1u16.to_le_bytes());
        put(34, &8u16.to_le_bytes());
        put(36, b"data");
        put(40, &u32::try_from(data).unwrap().to_le_bytes());
        put(44, samples);
        44 + data
    }

    /// A WAV reads its format and samples; 8-bit samples centre on 128; a file that is not RIFF
    /// is refused.
    #[test]
    fn a_wav_reads() {
        let mut buffer = [0u8; 64];
        let length = wav(&[128, 255, 0, 192], 22_050, &mut buffer);
        let read = Wav::parse(&buffer[..length]).unwrap();
        assert_eq!((read.rate, read.channels, read.bits, read.frames()), (22_050, 1, 8, 4));
        assert_eq!([read.sample(0), read.sample(1), read.sample(2)], [0, 127 << 8, -128 << 8]);
        assert_eq!(Wav::parse(b"nope"), Err(WavError::NotRiff));
    }

    /// Two voices sum; a voice at half the output rate holds each sample for two frames, so two
    /// samples last four; voices end and free themselves; the sum clamps.
    #[test]
    fn voices_mix() {
        let (mut a, mut b) = ([0u8; 64], [0u8; 64]);
        let la = wav(&[192, 192], 22_050, &mut a);
        let lb = wav(&[160, 160, 160, 160], 44_100, &mut b);
        let mut mixer = Mixer::new(44_100);
        assert!(mixer.play(Wav::parse(&a[..la]).unwrap(), 256));
        assert!(mixer.play(Wav::parse(&b[..lb]).unwrap(), 256));
        let mut out = [0i16; 12];
        mixer.mix(&mut out);
        // Full volume is Miles' 2047 of 2048 (`Voice::gains`).
        let both = i16::try_from((64i32 << 8) * 2047 / 2048 + (32i32 << 8) * 2047 / 2048).unwrap();
        // Frames 0 to 3: the half-rate voice's two samples last four frames, as do the other's
        // four; frame 4 on, both have ended.
        assert_eq!([out[0], out[2], out[4], out[6]], [both; 4], "both voices, each frame");
        assert_eq!([out[8], out[10]], [0, 0], "both have ended");
        assert_eq!(mixer.playing(), 0, "and freed their voices");
        let mut loud = Mixer::new(22_050);
        for _ in 0..4 {
            loud.play(Wav::parse(&a[..la]).unwrap(), 256);
        }
        let mut clamped = [0i16; 2];
        loud.mix(&mut clamped);
        assert_eq!(clamped[0], i16::MAX, "the sum clamps");
    }

    /// A cue of record `sound` in `category`, one-shot, at `volume`, of normal priority.
    fn cue(sound: u16, category: u8, volume: u32) -> super::Cue {
        super::Cue { sound, instances_max: 4, volume, category, ..super::Cue::plain(volume) }
    }

    /// The option sets the channels: a voice per 100/16 percent, never below 8, and every voice
    /// stops when it changes. With the channels full of sounds of other categories, a new sound
    /// takes the channel of the voice ending soonest only if that voice ends before the new
    /// sound would.
    #[test]
    fn channels_limit_and_steal() {
        let mut buffer = [0u8; 160];
        let length = wav(&[200; 100], 22_050, &mut buffer);
        let long = Wav::parse(&buffer[..length]).unwrap();
        let mut mixer = Mixer::new(22_050);
        assert_eq!(mixer.set_channels_percent(0), super::CHANNELS_MIN, "the floor");
        assert_eq!(mixer.set_channels_percent(75), 12, "three quarters of the voices");
        assert_eq!(mixer.set_channels_percent(100), 16, "all of them");
        assert_eq!(mixer.set_channels_percent(50), 8, "half, which is the floor");
        assert_eq!(mixer.set_channels_percent(10), 8, "1.6 rounds to 2, raised to 8");
        for category in 1..=8 {
            assert!(mixer.start(long, cue(category.into(), category, 128)).is_some(), "free");
        }
        assert!(mixer.start(long, cue(9, 9, 128)).is_none(), "none ends before the newcomer");
        let mut out = [0i16; 20];
        mixer.mix(&mut out);
        assert!(mixer.start(long, cue(9, 9, 128)).is_some(), "now one ends sooner: it gives way");
        assert_eq!(mixer.playing(), 8, "still eight");
        mixer.set_channels_percent(100);
        assert_eq!(mixer.playing(), 0, "a new channel count stops everything");
    }

    /// When one category holds every channel, its next one-shot always takes the channel of
    /// the category's voice ending soonest (`ReplaceCategoryInstance`), however long it is.
    #[test]
    fn a_full_category_replaces_its_soonest() {
        let (mut long_bytes, mut short_bytes) = ([0u8; 160], [0u8; 64]);
        let long_length = wav(&[200; 100], 22_050, &mut long_bytes);
        let long = Wav::parse(&long_bytes[..long_length]).unwrap();
        let short_length = wav(&[200; 10], 22_050, &mut short_bytes);
        let short = Wav::parse(&short_bytes[..short_length]).unwrap();
        let mut mixer = Mixer::new(22_050);
        mixer.set_channels_percent(0);
        let mut handles = [None; 8];
        for (n, handle) in (1u16..).zip(handles.iter_mut()) {
            let sound = if n == 5 { short } else { long };
            *handle = mixer.start(sound, cue(n, 3, 128));
        }
        assert!(handles.iter().all(Option::is_some), "eight channels, one category");
        let newcomer = mixer.start(long, cue(20, 3, 128)).expect("the category makes room");
        assert!(!mixer.active(handles[4].unwrap()), "the short one, ending soonest, gave way");
        assert!(mixer.sounding(newcomer) && mixer.playing() == 8, "in its channel");
    }

    /// `StopAllOneShotSounds` (1005cc9e) stops every sound but the looping ones.
    #[test]
    fn stopping_the_one_shots_leaves_the_loops() {
        let mut buffer = [0u8; 160];
        let length = wav(&[200; 100], 22_050, &mut buffer);
        let long = Wav::parse(&buffer[..length]).unwrap();
        let mut mixer = Mixer::new(22_050);
        let bed = super::Cue { looping: true, ..cue(1, 1, 100) };
        let bed = mixer.start(long, bed).expect("a free channel");
        let shot = mixer.start(long, cue(2, 2, 128)).expect("a free channel");
        let other = mixer.start(long, cue(3, 3, 128)).expect("a free channel");
        assert_eq!(mixer.stop_one_shots(), 2, "the two one-shots");
        assert!(mixer.sounding(bed), "the bed plays on");
        assert!(!mixer.active(shot) && !mixer.active(other), "the one-shots are gone");
        assert_eq!(mixer.stop_one_shots(), 0, "nothing more to stop");
    }

    /// An urgent sound (category 49, priority 0) takes the channel of a less important one-shot
    /// even when it would not end first; a less important sound never displaces it; and a
    /// looping voice it displaces waits in the paused queue, its handle still good.
    #[test]
    fn urgent_sounds_come_first() {
        let mut buffer = [0u8; 160];
        let long_length = wav(&[200; 100], 22_050, &mut buffer);
        let long = Wav::parse(&buffer[..long_length]).unwrap();
        let mut mixer = Mixer::new(22_050);
        mixer.set_channels_percent(0);
        let bed = super::Cue { looping: true, ..cue(1, 1, 100) };
        let bed = mixer.start(long, bed).expect("a free channel");
        for category in 2..=8 {
            assert!(mixer.start(long, cue(category.into(), category, 128)).is_some(), "free");
        }
        let alert = mixer.start(long, super::Cue::urgent(256)).expect("urgent is never refused");
        assert!(mixer.sounding(alert), "it plays at once");
        assert_eq!((mixer.playing(), mixer.paused()), (8, 0), "a one-shot gave way, not the bed");
        assert!(mixer.sounding(bed), "the bed kept its channel: one-shots go first");
        let second = mixer.start(long, super::Cue::urgent(256)).expect("urgent again");
        assert!(mixer.sounding(second), "a second takes a one-shot's channel too");
        for _ in 0..6 {
            assert!(mixer.start(long, super::Cue::urgent(256)).is_some(), "the rest of them");
        }
        assert!(!mixer.sounding(bed) && mixer.active(bed), "the bed waits, paused");
        assert!(mixer.set(bed, 80, 0), "and can still be turned");
        assert!(mixer.start(long, cue(30, 9, 256)).is_none(), "nothing gives way to normal");
    }

    /// A looping sound that waits for a channel, every one of them playing, is stopped where it
    /// waits: no channel falls free for it.
    #[test]
    fn a_paused_sound_stops_while_every_channel_plays() {
        let mut buffer = [0u8; 160];
        let length = wav(&[200; 100], 22_050, &mut buffer);
        let long = Wav::parse(&buffer[..length]).unwrap();
        let mut mixer = Mixer::new(22_050);
        for at in 0..u16::try_from(super::VOICES_MAX).unwrap() {
            let category = u8::try_from(at + 1).unwrap();
            assert!(mixer.start(long, cue(at + 1, category, 128)).is_some(), "free");
        }
        let bed = super::Cue { looping: true, ..cue(40, 40, 128) };
        let bed = mixer.start(long, bed).expect("queued");
        assert!(!mixer.sounding(bed) && mixer.active(bed), "it waits");
        assert!(mixer.stop(bed), "it was there");
        assert_eq!((mixer.playing(), mixer.paused()), (super::VOICES_MAX, 0), "the rest play on");
        assert!(!mixer.stop(bed), "gone");
    }

    /// The scavenger, once a second of output: a paused looping sound comes back as soon as a
    /// channel is free, at a random place in its sound; a looping voice turned inaudible is
    /// paused and comes back when turned up; an inaudible one-shot is cleared.
    #[test]
    fn the_scavenger_pauses_and_resumes() {
        let (mut long_bytes, mut short_bytes) = ([0u8; 160], [0u8; 64]);
        let long_length = wav(&[200; 100], 100, &mut long_bytes);
        let long = Wav::parse(&long_bytes[..long_length]).unwrap();
        let short_length = wav(&[200; 10], 100, &mut short_bytes);
        let short = Wav::parse(&short_bytes[..short_length]).unwrap();
        // An output of 100 frames a second, so one second is 100 frames.
        let mut mixer = Mixer::new(100);
        mixer.set_channels_percent(0);
        for category in 1..=7 {
            assert!(mixer.start(long, cue(category.into(), category, 128)).is_some(), "free");
        }
        assert!(mixer.start(short, cue(8, 8, 128)).is_some(), "the last channel, briefly");
        let bed = super::Cue { looping: true, ..cue(9, 9, 128) };
        let bed = mixer.start(long, bed).expect("queued");
        assert!(!mixer.sounding(bed) && mixer.paused() == 1, "no channel yet: paused");
        let mut out = [0i16; 2 * 100];
        mixer.mix(&mut out[..2 * 99]);
        assert!(!mixer.sounding(bed), "the short one ended, but the scavenger has not passed");
        mixer.mix(&mut out[..2]);
        assert!(mixer.sounding(bed) && mixer.paused() == 0, "a second on, it has the channel");
        assert!(mixer.set(bed, 2, 0), "turned inaudible");
        mixer.mix(&mut out[..2 * 100]);
        assert!(!mixer.sounding(bed) && mixer.active(bed), "paused while inaudible");
        assert!(mixer.set(bed, 128, 0), "turned up");
        mixer.mix(&mut out[..2 * 100]);
        assert!(mixer.sounding(bed), "and back");
        let mut longer_bytes = [0u8; 300];
        let longer = wav(&[200; 250], 100, &mut longer_bytes);
        let longer = Wav::parse(&longer_bytes[..longer]).unwrap();
        let faint = mixer.start(longer, cue(40, 40, 2)).expect("a free channel");
        mixer.mix(&mut out[..2 * 100]);
        assert!(!mixer.active(faint), "an inaudible one-shot is cleared before its end");
    }

    /// Looping voices start at a random place, drawn from the manager's generator seeded 1:
    /// two mixers given the same calls agree sample for sample.
    #[test]
    fn loops_start_at_random_places() {
        let mut buffer = [0u8; 160];
        let samples: [u8; 100] = core::array::from_fn(|n| u8::try_from(n * 2).unwrap());
        let ramp_length = wav(&samples, 22_050, &mut buffer);
        let ramp = Wav::parse(&buffer[..ramp_length]).unwrap();
        let (mut first, mut second) = (Mixer::new(22_050), Mixer::new(22_050));
        let bed = super::Cue { looping: true, ..cue(1, 1, 256) };
        for mixer in [&mut first, &mut second] {
            let opening = mixer.start(ramp, bed).unwrap();
            assert!(mixer.stop(opening), "the first draw spent");
            assert!(mixer.start(ramp, bed).is_some(), "a second loop");
        }
        let (mut a, mut b) = ([0i16; 8], [0i16; 8]);
        first.mix(&mut a);
        second.mix(&mut b);
        assert_eq!(a, b, "one generator, one start");
        assert_ne!(a[0], -128 << 8, "not from the first sample");
    }

    /// A record at its instance limit is refused while its playing instance is audible, and
    /// replaces it once that one is nearly silent; a silent one-shot is refused; a record
    /// allowed no instances never plays.
    #[test]
    fn instances_limit() {
        let mut buffer = [0u8; 160];
        let length = wav(&[200; 100], 22_050, &mut buffer);
        let sound = Wav::parse(&buffer[..length]).unwrap();
        let cue = super::Cue { instances_max: 1, ..cue(5, 1, 200) };
        let mut mixer = Mixer::new(22_050);
        let first = mixer.start(sound, cue).unwrap();
        assert!(mixer.start(sound, cue).is_none(), "one instance at most");
        assert!(mixer.start(sound, super::Cue { sound: 6, ..cue }).is_some(), "another record");
        assert!(mixer.set(first, 2, 0), "turned nearly silent");
        let second = mixer.start(sound, cue).unwrap();
        assert!(!mixer.active(first) && mixer.active(second), "the quiet one is replaced");
        assert!(mixer.start(sound, super::Cue { volume: 0, sound: 7, ..cue }).is_none());
        assert!(mixer.start(sound, super::Cue { instances_max: 0, sound: 8, ..cue }).is_none());
        let unmade = super::Cue { category: super::CATEGORIES, sound: 9, ..cue };
        assert!(mixer.start(sound, unmade).is_none(), "a category the game never made");
    }

    /// A voice panned hard right is silent on the left; a looping voice starts over instead
    /// of ending, until stopped; the master volume scales the output; a stereo file keeps its
    /// two sides.
    #[test]
    fn pan_loop_master_and_stereo() {
        let mut buffer = [0u8; 64];
        let length = wav(&[192, 192], 22_050, &mut buffer);
        let sound = Wav::parse(&buffer[..length]).unwrap();
        let mut mixer = Mixer::new(22_050);
        let looped = super::Cue { pan: 256, looping: true, ..cue(1, 1, 256) };
        let voice = mixer.start(sound, looped).unwrap();
        let mut out = [0i16; 12];
        mixer.mix(&mut out);
        let full = i16::try_from((64i32 << 8) * 2047 / 2048).unwrap();
        assert_eq!([out[0], out[1]], [0, full], "all on the right");
        assert_eq!([out[10], out[11]], [0, full], "six frames of a two-frame sound: looped");
        assert!(mixer.set(voice, 256, -128), "turned half left");
        mixer.mix(&mut out[..2]);
        // Pan 32 of Miles' 127: the far side 64 of its table's 128, 1016 of 2048.
        assert_eq!(
            [out[0], out[1]],
            [full, i16::try_from((64i32 << 8) * 1016 / 2048).unwrap()],
            "the far side halves"
        );
        mixer.set_master(128);
        mixer.mix(&mut out[..2]);
        // The master at 64 of 127: the near side 1024, the far 512.
        assert_eq!([out[0], out[1]], [32 << 8, 16 << 8], "the master halves both");
        assert!(mixer.stop(voice) && !mixer.active(voice), "stopped");
        assert!(!mixer.set(voice, 1, 0), "a stale handle changes nothing");
        let mut stereo = [0u8; 48];
        stereo[..44].copy_from_slice(&buffer[..44]);
        stereo[22] = 2; // two channels
        stereo[44..48].copy_from_slice(&[255, 0, 255, 0]);
        stereo[40..44].copy_from_slice(&4u32.to_le_bytes());
        let parsed = Wav::parse(&stereo).unwrap();
        assert_eq!(parsed.sample_pair(1), (127 << 8, -128 << 8), "left and right apart");
        let mut sides = Mixer::new(22_050);
        assert!(sides.play(parsed, 256));
        sides.mix(&mut out[..2]);
        let scaled = |sample: i32| i16::try_from(sample * 2047 / 2048).unwrap();
        assert_eq!([out[0], out[1]], [scaled(127 << 8), scaled(-128 << 8)], "mixed apart");
    }
}
