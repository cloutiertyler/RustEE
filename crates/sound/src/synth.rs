//! A DLS level 1 wavetable synthesizer, as DirectMusic's software synthesizer plays the game's
//! collections: each note finds its instrument's region for the key, plays that region's wave
//! repitched from its unity note (linear interpolation, forward loops), shaped by the
//! articulation's volume envelope and LFO, at the channel's volume, expression and pan, and
//! sums into stereo. `notes/sound.md` 7.4 lists what is approximated.
//!
//! Units follow DLS: an envelope's level is a share of 96 dB (attenuation = 96 dB × (1 −
//! level)) after an attack that rises linearly in amplitude; velocity, volume and expression
//! each give a gain of their square (DLS's concave curve, 40·log10 of the value); a wave's gain
//! and the LFO's depth on volume are centibels; pitches are cents.
//!
//! The render works in blocks of [`BLOCK`] frames: pitch, envelope and LFO are evaluated at
//! block edges and the gain ramps linearly across the block, so the per-frame loop only reads,
//! interpolates and sums.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "a synthesizer moves between frames, cents and gains in f32 within known ranges"
)]

use crate::dls::{Articulation, Collection, Region, TIME_ZERO};

/// Where a song's instruments come from: its own collection, and the system's General MIDI set
/// (`gm.dls` on Windows), when the machine has one.
#[derive(Clone, Copy, Debug)]
pub struct Sets<'a> {
    pub own: Collection<'a>,
    pub general: Option<Collection<'a>>,
}

impl<'a> Sets<'a> {
    /// The General MIDI set, or the song's own.
    pub fn of(&self, general: bool) -> Option<&Collection<'a>> {
        if general { self.general.as_ref() } else { Some(&self.own) }
    }
}

/// Voices sounding at once.
pub const VOICES: usize = 64;
/// Performance channels.
pub const CHANNELS: usize = 32;
/// Frames between evaluations of pitch, envelope and LFO.
pub const BLOCK: usize = 64;
/// The shortest release, so that a note's end never clicks (DLS lets it be zero) **[gap]**.
const RELEASE_SECONDS_MIN: f32 = 0.01;
/// The output's headroom: the sum of voices is scaled by this before clipping **[gap]**.
const HEADROOM: f32 = 0.7;

const _: () = assert!(BLOCK.is_power_of_two() && BLOCK <= 256);
const _: () = assert!(CHANNELS <= 64);

/// 2 to the power `x`, for the synthesizer's conversions (core has no `powf`): the integer part
/// in the exponent bits, the fraction by its Taylor series to the seventh power, good to about 2e-6.
/// Just below 0 the fraction rounds up to 1 itself, where the series still holds.
pub fn exp2(x: f32) -> f32 {
    let x = x.clamp(-120.0, 120.0);
    let whole = x as i32 - i32::from(x < 0.0 && x != (x as i32) as f32);
    // A negative `x` within half a step of its whole number leaves a fraction that rounds to 1:
    // it is that whole number.
    let (whole, f) = match x - whole as f32 {
        f if f < 1.0 => (whole, f),
        _ => (whole + 1, 0.0),
    };
    let poly = 1.0
        + f * (core::f32::consts::LN_2
            + f * (0.240_226_5
                + f * (0.055_504_1
                    + f * (0.009_618_1
                        + f * (0.001_333_4 + f * (0.000_154_0 + f * 0.000_015_3))))));
    let scale = f32::from_bits(((whole + 127) as u32) << 23);
    assert!((0.0..=1.0).contains(&f), "a fraction");
    assert!(scale > 0.0, "a normal power of two");
    poly * scale
}

/// The sine of `turns` whole turns, by a polynomial on the quarter wave.
pub fn sine(turns: f32) -> f32 {
    let t = turns - (turns as i32) as f32;
    let t = if t < 0.0 { t + 1.0 } else { t };
    // Fold into [-0.25, 0.25]: sin(2π t) is symmetric about the quarter turns.
    let t = if t > 0.75 {
        t - 1.0
    } else if t > 0.25 {
        0.5 - t
    } else {
        t
    };
    let x = t * core::f32::consts::TAU;
    let x2 = x * x;
    let value = x * (1.0 - x2 / 6.0 * (1.0 - x2 / 20.0 * (1.0 - x2 / 42.0 * (1.0 - x2 / 72.0))));
    assert!((-0.25..=0.25).contains(&t), "folded");
    assert!(value.abs() <= 1.0001, "a sine");
    value
}

/// A DLS time (timecents times 65,536) in seconds; the "none" value is zero.
fn seconds(timecents: i32) -> f32 {
    if timecents == TIME_ZERO {
        return 0.0;
    }
    let seconds = exp2(timecents as f32 / 65_536.0 / 1200.0);
    assert!(seconds >= 0.0, "a time");
    assert!(seconds.is_finite(), "a finite time");
    seconds
}

/// Centibels as a gain.
fn gain_of(centibels: f32) -> f32 {
    let gain = exp2(centibels / 200.0 * core::f32::consts::LOG2_10);
    assert!(gain >= 0.0, "a gain");
    assert!(gain.is_finite(), "finite");
    gain
}

/// One channel's state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Channel {
    /// The instrument, by its position in its set.
    pub instrument: Option<u16>,
    /// Whether that set is the General MIDI one ([`Sets::general`]).
    pub general: bool,
    pub volume: u8,
    pub expression: u8,
    pub pan: u8,
    /// Pitch bend, -8192 to 8191 (two semitones either way).
    pub bend: i16,
    pub wheel: u8,
    pub transpose: i16,
}

/// A channel before its band: no instrument, MIDI's reset values.
pub const RESET: Channel = Channel {
    instrument: None,
    general: false,
    volume: 100,
    expression: 127,
    pan: 64,
    bend: 0,
    wheel: 0,
    transpose: 0,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Off,
    Attack,
    Decay,
    Sustain,
    Release,
}

/// One sounding note.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Voice {
    stage: Stage,
    channel: u8,
    key: u8,
    group: u16,
    wave: u32,
    /// Whether the wave is the General MIDI set's.
    general: bool,
    /// Position in frames, 32.32 fixed point.
    position: u64,
    loop_start: u64,
    loop_end: u64,
    end: u64,
    looped: bool,
    /// The pitch before bend and LFO, in cents from the wave's own rate at the output rate.
    cents: f32,
    level: f32,
    attack_step: f32,
    decay_step: f32,
    sustain: f32,
    release_step: f32,
    /// Velocity and the wave's gain.
    gain: f32,
    /// The gain applied at the end of the last block, ramped from.
    applied: (f32, f32),
    lfo_phase: f32,
    lfo_step: f32,
    lfo_delay: u32,
    lfo_to_gain: f32,
    lfo_to_pitch: f32,
    wheel_to_pitch: f32,
    /// Frames left before the note is released.
    held: u64,
    /// Frames to wait before the note starts, inside its first block.
    delay: u32,
    serial: u32,
}

const SILENT: Voice = Voice {
    stage: Stage::Off,
    channel: 0,
    key: 0,
    group: 0,
    wave: 0,
    general: false,
    position: 0,
    loop_start: 0,
    loop_end: 0,
    end: 0,
    looped: false,
    cents: 0.0,
    level: 0.0,
    attack_step: 1.0,
    decay_step: 0.0,
    sustain: 1.0,
    release_step: 1.0,
    gain: 0.0,
    applied: (0.0, 0.0),
    lfo_phase: 0.0,
    lfo_step: 0.0,
    lfo_delay: 0,
    lfo_to_gain: 0.0,
    lfo_to_pitch: 0.0,
    wheel_to_pitch: 0.0,
    held: 0,
    delay: 0,
    serial: 0,
};

/// A note to start: its channel, key, velocity, length in frames and the frames into the next
/// block it starts at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoteOn {
    pub channel: u8,
    pub key: u8,
    pub velocity: u8,
    pub frames: u64,
    pub delay: u32,
}

/// The synthesizer: its channels and voices, at one output rate.
#[derive(Clone, Debug)]
pub struct Synth {
    pub channels: [Channel; CHANNELS],
    voices: [Voice; VOICES],
    rate: u32,
    serial: u32,
}

impl Synth {
    pub fn new(rate: u32) -> Synth {
        assert!((8_000..=192_000).contains(&rate), "an audio rate");
        let synth =
            Synth { channels: [RESET; CHANNELS], voices: [SILENT; VOICES], rate, serial: 0 };
        assert_eq!(synth.sounding(), 0, "silent");
        synth
    }

    /// Voices sounding.
    pub fn sounding(&self) -> u32 {
        let count = self.voices.iter().filter(|v| v.stage != Stage::Off).count();
        assert!(count <= VOICES, "within the voices");
        assert!(self.rate > 0, "a rate");
        count as u32
    }

    /// The voice a new note takes: a free one, else the quietest releasing one, else the oldest.
    fn free_voice(&self) -> usize {
        if let Some(free) = self.voices.iter().position(|v| v.stage == Stage::Off) {
            return free;
        }
        let releasing = self.voices.iter().enumerate().filter(|(_, v)| v.stage == Stage::Release);
        let quietest = releasing.min_by(|a, b| a.1.level.total_cmp(&b.1.level)).map(|(n, _)| n);
        let oldest = self.voices.iter().enumerate().min_by_key(|(_, v)| v.serial).map(|(n, _)| n);
        let chosen = quietest.or(oldest).unwrap_or(0);
        assert!(chosen < VOICES, "a voice");
        assert!(self.voices.iter().all(|v| v.stage != Stage::Off), "none was free");
        chosen
    }

    /// Starts `note` with the instrument of `sets` on its channel; returns whether it sounds.
    pub fn note_on(&mut self, sets: &Sets<'_>, note: NoteOn) -> bool {
        assert!(usize::from(note.channel) < CHANNELS, "a channel");
        assert!(note.delay < BLOCK as u32, "inside the block");
        let channel = self.channels[usize::from(note.channel)];
        let Some(instrument) = channel.instrument else { return false };
        let Some(collection) = sets.of(channel.general) else { return false };
        let key = i32::from(note.key) + i32::from(channel.transpose);
        let Ok(key) = u8::try_from(key) else { return false };
        if key > 127 || note.velocity == 0 {
            return false;
        }
        let Some(region) = collection.region(instrument, key, note.velocity.min(127)) else {
            return false;
        };
        let Some(wave) = collection.wave(region.wave) else { return false };
        let frames = u64::from(wave.frames());
        if frames < 2 {
            return false;
        }
        if region.group != 0 {
            for voice in &mut self.voices {
                if voice.stage != Stage::Off
                    && voice.channel == note.channel
                    && voice.group == region.group
                {
                    voice.stage = Stage::Release;
                    voice.release_step = 1.0 / (RELEASE_SECONDS_MIN * self.rate as f32);
                }
            }
        }
        let slot = self.free_voice();
        self.serial = self.serial.wrapping_add(1);
        self.voices[slot] = self.voice(&region, (wave.rate, frames), (key, note));
        assert!(self.voices[slot].stage != Stage::Off, "the voice sounds");
        true
    }

    /// A voice for `region`'s wave (its rate and frames) playing `key` for `note`.
    fn voice(
        &self,
        region: &Region,
        (rate, frames): (u32, u64),
        (key, note): (u8, NoteOn),
    ) -> Voice {
        let art: &Articulation = &region.articulation;
        let sample = region.sample;
        let output = self.rate as f32;
        let velocity = f32::from(note.velocity.min(127)) / 127.0;
        let attack = seconds(art.attack).max(0.0)
            * exp2(
                art.velocity_to_attack as f32 / 65_536.0 / 1200.0 * f32::from(note.velocity)
                    / 128.0,
            );
        let attack =
            if art.attack == TIME_ZERO && art.velocity_to_attack == 0 { 0.0 } else { attack };
        let decay = if art.decay == TIME_ZERO {
            0.0
        } else {
            seconds(art.decay)
                * exp2(art.key_to_decay as f32 / 65_536.0 / 1200.0 * f32::from(key) / 128.0)
        };
        let release = seconds(art.release).max(RELEASE_SECONDS_MIN);
        let sustain = (art.sustain as f32 / 65_536.0 / 1000.0).clamp(0.0, 1.0);
        let lfo_hertz = 440.0 * exp2((art.lfo_frequency as f32 / 65_536.0 - 6900.0) / 1200.0);
        let pitch = f32::from(key) - f32::from(sample.unity);
        let cents =
            pitch * 100.0 + f32::from(sample.fine_cents) + 1200.0 * log2_ratio(rate, self.rate);
        let (loop_start, loop_end, looped) = match sample.looped {
            Some((start, length))
                if u64::from(start) + u64::from(length) <= frames && start < u32::MAX =>
            {
                (u64::from(start), u64::from(start) + u64::from(length), true)
            }
            _ => (0, frames, false),
        };
        let voice = Voice {
            stage: if attack > 0.0 { Stage::Attack } else { Stage::Decay },
            channel: note.channel,
            key,
            group: region.group,
            wave: region.wave,
            general: self.channels[usize::from(note.channel)].general,
            position: 0,
            loop_start: loop_start << 32,
            loop_end: loop_end << 32,
            end: (frames - 1) << 32,
            looped,
            cents,
            level: if attack > 0.0 { 0.0 } else { 1.0 },
            attack_step: if attack > 0.0 { 1.0 / (attack * output) } else { 1.0 },
            decay_step: if decay > 0.0 { 1.0 / (decay * output) } else { 1.0 },
            sustain,
            release_step: 1.0 / (release * output),
            gain: velocity * velocity * gain_of(sample.gain as f32 / 65_536.0),
            applied: (0.0, 0.0),
            lfo_phase: 0.0,
            lfo_step: lfo_hertz / output,
            lfo_delay: (seconds(art.lfo_delay) * output) as u32,
            lfo_to_gain: art.lfo_to_gain as f32 / 65_536.0,
            lfo_to_pitch: art.lfo_to_pitch as f32 / 65_536.0,
            wheel_to_pitch: art.wheel_to_pitch as f32 / 65_536.0,
            held: note.frames.max(1),
            delay: note.delay,
            serial: self.serial,
        };
        assert!(voice.end > 0, "a wave of two frames at least");
        assert!(voice.loop_end <= frames << 32, "a loop inside the wave");
        voice
    }

    /// Releases every voice (the song stops).
    pub fn release_all(&mut self) {
        for voice in &mut self.voices {
            if voice.stage != Stage::Off {
                voice.stage = Stage::Release;
            }
        }
        assert!(self.voices.iter().all(|v| v.stage == Stage::Off || v.stage == Stage::Release));
        assert!(self.sounding() as usize <= VOICES, "within the voices");
    }

    /// Renders `frames` (at most [`BLOCK`]) into `out` (stereo, added to what is there).
    pub fn render_block(&mut self, sets: &Sets<'_>, out: &mut [f32]) {
        let frames = out.len() / 2;
        assert!(frames <= BLOCK, "one block at most");
        assert_eq!(out.len() % 2, 0, "whole frames");
        for n in 0..VOICES {
            if self.voices[n].stage == Stage::Off {
                continue;
            }
            let channel = self.channels[usize::from(self.voices[n].channel)];
            let wave =
                sets.of(self.voices[n].general).and_then(|set| set.wave(self.voices[n].wave));
            match wave {
                Some(wave) => voice_block(&mut self.voices[n], &channel, wave.data, wave.bits, out),
                None => self.voices[n].stage = Stage::Off,
            }
        }
    }

    /// Renders into signed 16-bit stereo, replacing what is there.
    pub fn render(&mut self, sets: &Sets<'_>, out: &mut [i16]) {
        assert_eq!(out.len() % 2, 0, "whole frames");
        let mut mix = [0.0f32; BLOCK * 2];
        for chunk in out.chunks_mut(BLOCK * 2) {
            let mix = &mut mix[..chunk.len()];
            mix.fill(0.0);
            self.render_block(sets, mix);
            clip_into(mix, chunk, (1.0, 1.0));
        }
        assert!(self.sounding() as usize <= VOICES, "within the voices");
    }
}

/// The sum scaled by the headroom and a volume ramping from `volumes.0` to `volumes.1` across
/// the block, rounded and clipped to 16 bits.
pub fn clip_into(mix: &[f32], out: &mut [i16], volumes: (f32, f32)) {
    assert_eq!(mix.len(), out.len(), "a sample for a sample");
    assert!(volumes.0 >= 0.0 && volumes.1 >= 0.0, "volumes");
    let frames = (mix.len() / 2).max(1) as f32;
    let step = (volumes.1 - volumes.0) / frames * HEADROOM;
    let mut gain = volumes.0 * HEADROOM;
    for (o, m) in out.chunks_exact_mut(2).zip(mix.chunks_exact(2)) {
        o[0] = (m[0] * gain).clamp(-32_768.0, 32_767.0) as i16;
        o[1] = (m[1] * gain).clamp(-32_768.0, 32_767.0) as i16;
        gain += step;
    }
}

/// log2 of `from / to`, for repitching a wave of rate `from` at output rate `to`.
fn log2_ratio(from: u32, to: u32) -> f32 {
    assert!(from > 0 && to > 0, "rates");
    // Rates are whole hertz; a short series on the bits is plenty for a ratio near one octave.
    let ratio = from as f32 / to as f32;
    let bits = ratio.to_bits();
    let exponent = ((bits >> 23) & 0xff) as i32 - 127;
    let mantissa = f32::from_bits((bits & 0x007f_ffff) | 0x3f80_0000);
    // log2 of the mantissa in [1, 2) by Newton's step on exp2.
    let mut guess = mantissa - 1.0;
    for _ in 0..4 {
        guess -= (exp2(guess) - mantissa) / (exp2(guess) * core::f32::consts::LN_2);
    }
    let result = exponent as f32 + guess;
    assert!(result.abs() < 32.0, "a ratio of audio rates");
    result
}

/// The envelope's gain for its level: linear while attacking, else 96 dB over the level.
fn envelope_gain(stage: Stage, level: f32) -> f32 {
    let gain = if stage == Stage::Attack { level } else { gain_of(-960.0 * (1.0 - level)) };
    assert!(gain >= 0.0, "a gain");
    assert!(gain <= 1.0001, "at most full");
    if level <= 0.0 { 0.0 } else { gain }
}

/// Advances `voice`'s envelope by `frames`.
fn advance_envelope(voice: &mut Voice, frames: f32) {
    assert!(frames >= 0.0, "time goes forward");
    match voice.stage {
        Stage::Attack => {
            voice.level += voice.attack_step * frames;
            if voice.level >= 1.0 {
                voice.level = 1.0;
                voice.stage = Stage::Decay;
            }
        }
        Stage::Decay => {
            voice.level -= voice.decay_step * frames;
            if voice.level <= voice.sustain {
                voice.level = voice.sustain;
                voice.stage = Stage::Sustain;
            }
        }
        Stage::Release => {
            voice.level -= voice.release_step * frames;
            if voice.level <= 0.0 {
                voice.level = 0.0;
                voice.stage = Stage::Off;
            }
        }
        Stage::Sustain | Stage::Off => {}
    }
    assert!(voice.level >= 0.0 && voice.level <= 1.0, "a level");
}

/// One voice's block: the controls at the block's end, then the frames.
fn voice_block(voice: &mut Voice, channel: &Channel, data: &[u8], bits: u16, out: &mut [f32]) {
    let frames = out.len() / 2;
    let skip = (voice.delay as usize).min(frames);
    voice.delay -= skip as u32;
    let playing = frames - skip;
    if playing == 0 {
        return;
    }
    if voice.held <= playing as u64 && voice.stage != Stage::Release {
        voice.stage = Stage::Release;
    }
    voice.held = voice.held.saturating_sub(playing as u64);
    advance_envelope(voice, playing as f32);
    let lfo = if voice.lfo_delay > 0 {
        voice.lfo_delay = voice.lfo_delay.saturating_sub(playing as u32);
        0.0
    } else {
        voice.lfo_phase = (voice.lfo_phase + voice.lfo_step * playing as f32).fract_turn();
        sine(voice.lfo_phase)
    };
    let wheel = f32::from(channel.wheel) / 128.0;
    let bend = f32::from(channel.bend) / 8192.0 * 200.0;
    let cents = voice.cents + bend + lfo * (voice.lfo_to_pitch + wheel * voice.wheel_to_pitch);
    let step = (exp2(cents / 1200.0) * 4_294_967_296.0) as u64;
    let mix = |v: u8| {
        let share = f32::from(v) / 127.0;
        share * share
    };
    let level = voice.gain
        * envelope_gain(voice.stage, voice.level)
        * gain_of(lfo * voice.lfo_to_gain)
        * mix(channel.volume)
        * mix(channel.expression);
    let pan = f32::from(channel.pan.min(127)) / 127.0;
    let target = (level * sine(0.25 * (1.0 - pan) + 0.25), level * sine(0.25 * pan));
    let ramp = 1.0 / playing as f32;
    let deltas = ((target.0 - voice.applied.0) * ramp, (target.1 - voice.applied.1) * ramp);
    let mut gains = voice.applied;
    let wide = bits == 16;
    for frame in out[skip * 2..].chunks_exact_mut(2) {
        let at = (voice.position >> 32) as usize;
        let next = if voice.looped && (voice.position >> 32) + 1 >= voice.loop_end >> 32 {
            (voice.loop_start >> 32) as usize
        } else {
            at + 1
        };
        let (a, b) = (read(data, at, wide), read(data, next, wide));
        let fraction = (voice.position & 0xffff_ffff) as f32 / 4_294_967_296.0;
        let value = a + (b - a) * fraction;
        frame[0] += value * gains.0;
        frame[1] += value * gains.1;
        gains = (gains.0 + deltas.0, gains.1 + deltas.1);
        voice.position += step;
        if voice.looped && voice.position >= voice.loop_end {
            voice.position -= voice.loop_end - voice.loop_start;
        } else if !voice.looped && voice.position >= voice.end {
            voice.stage = Stage::Off;
            break;
        }
    }
    voice.applied = target;
    if voice.stage == Stage::Off {
        voice.applied = (0.0, 0.0);
    }
}

/// Frame `at` of 8- or 16-bit mono data, as a 16-bit value (silence past the end).
fn read(data: &[u8], at: usize, wide: bool) -> f32 {
    if wide {
        data.get(at * 2..at * 2 + 2).map_or(0.0, |p| f32::from(i16::from_le_bytes([p[0], p[1]])))
    } else {
        data.get(at).map_or(0.0, |b| (f32::from(*b) - 128.0) * 256.0)
    }
}

/// A phase kept within one turn.
trait Turn {
    fn fract_turn(self) -> f32;
}

impl Turn for f32 {
    fn fract_turn(self) -> f32 {
        let turned = self - (self as i32) as f32;
        assert!((0.0..1.0).contains(&turned) || self < 0.0, "within a turn");
        assert!(turned.is_finite(), "finite");
        turned
    }
}

#[cfg(test)]
mod tests {
    use super::{exp2, log2_ratio, sine};

    /// The conversions agree with the standard library's to a few parts in a million, just below
    /// 0 too (where the fraction rounds up to 1), and the sine is a sine.
    #[test]
    fn conversions_are_close() {
        extern crate std;
        for x in [-20.0f32, -3.5, -1.0, -0.25, -1e-9, 0.0, 0.3, 1.0, 7.75] {
            let exact = 2f64.powf(f64::from(x));
            assert!(((f64::from(exp2(x)) - exact) / exact).abs() < 1e-5, "exp2({x})");
        }
        for tiny in [-1e-9f32, -1e-30, -f32::MIN_POSITIVE] {
            assert_eq!(exp2(tiny), 1.0, "exp2({tiny}): the fraction rounds to 1");
        }
        for t in [0.0f32, 0.1, 0.25, 0.4, 0.5, 0.8, 1.3, -0.2] {
            let exact = (f64::from(t) * std::f64::consts::TAU).sin();
            assert!((f64::from(sine(t)) - exact).abs() < 1e-3, "sine({t})");
        }
        assert!((log2_ratio(22_050, 44_100) + 1.0).abs() < 1e-5, "an octave down");
        assert!((log2_ratio(48_000, 44_100) - (48_000f64 / 44_100.0).log2() as f32).abs() < 1e-5);
    }
}
