//! The song's reverb (`SetReverbStyle`, `notes/sound.md` 7.4): the four values each `dbmusic`
//! record holds (`EEMusicObject` `+0x20` to `+0x2c`, passed by `StartSong_005272be` and
//! `NextSong_005274a4` to `SEConductor::SetReverbStyle` as the input gain in decibels, the
//! high-frequency reverb time ratio, the reverb mix in decibels and the reverb time in
//! milliseconds), which are the fields of DirectSound's waves reverb effect.
//!
//! DirectMusic's own reverb runs inside Microsoft's code, which the port cannot read, so this
//! is a Schroeder reverberator tuned by those four values: four damped comb filters feeding two
//! all-pass filters per side, the combs' feedback set so a sound dies by 60 dB in the reverb
//! time, the damping set by the ratio, the wet signal added to the dry at the mix level. It
//! is an approximation of the sound, as the synthesizer is, and deterministic: single
//! precision adds and multiplies only, over fixed buffers.

use crate::synth::exp2;

/// The longest delay line, in frames: the longest comb with its spread at 48 kHz is 1,500.
const LINE_MAX: usize = 1536;
/// Combs per side.
const COMBS: usize = 4;
/// All-pass filters per side.
const ALLPASSES: usize = 2;
/// The comb delays in frames at 44,100 Hz (Freeverb's tuning); the right side adds `SPREAD`.
const COMB_DELAYS: [u32; COMBS] = [1116, 1188, 1277, 1356];
/// The all-pass delays in frames at 44,100 Hz.
const ALLPASS_DELAYS: [u32; ALLPASSES] = [556, 441];
/// Frames the right side's delays exceed the left's, for a wider image.
const SPREAD: u32 = 23;
/// The all-pass feedback.
const ALLPASS_GAIN: f32 = 0.5;
const _: () = assert!(ALLPASS_GAIN < 1.0, "a stable all-pass");
/// The input into the combs, so four of them sum near unity.
const COMB_INPUT: f32 = 0.25;
/// Decibels to a ratio: `10 ^ (d / 20)` is `2 ^ (d × LOG2_10 / 20)`.
const DECIBELS_TO_LOG2: f32 = core::f32::consts::LOG2_10 / 20.0;
/// The reverb time's range the effect takes (DirectSound's waves reverb), in milliseconds.
const TIME_RANGE: (f32, f32) = (0.001, 3_000.0);

const _: () = assert!(
    (COMB_DELAYS[COMBS - 1] + SPREAD) as u64 * 48_000 / 44_100 <= LINE_MAX as u64,
    "the delays fit at 48 kHz"
);

/// One side's delay line with a read position.
#[derive(Clone, Debug)]
struct Line {
    buffer: [f32; LINE_MAX],
    length: usize,
    position: usize,
}

impl Line {
    fn new(frames: u32, rate: u32) -> Line {
        let scaled = (u64::from(frames) * u64::from(rate) / 44_100).max(1);
        let length = usize::try_from(scaled).unwrap_or(1).min(LINE_MAX);
        assert!(length >= 1, "a delay");
        assert!(length <= LINE_MAX, "a delay that fits");
        Line { buffer: [0.0; LINE_MAX], length, position: 0 }
    }

    /// The oldest sample, then replaced by `put`, the line advancing one frame.
    fn swap(&mut self, put: f32) -> f32 {
        assert!(self.position < self.length, "a position in the line");
        assert!(self.length <= LINE_MAX, "a line within its buffer");
        let old = self.buffer[self.position];
        self.buffer[self.position] = put;
        self.position += 1;
        if self.position == self.length {
            self.position = 0;
        }
        old
    }
}

/// A damped comb filter: its line, its feedback and the low-pass state in its loop.
#[derive(Clone, Debug)]
struct Comb {
    line: Line,
    feedback: f32,
    damping: f32,
    held: f32,
}

impl Comb {
    fn run(&mut self, input: f32) -> f32 {
        assert!(self.feedback < 1.0, "a feedback that decays");
        assert!((0.0..1.0).contains(&self.damping), "a damping pole inside the unit circle");
        let out = self.line.buffer[self.line.position];
        self.held = out + self.damping * (self.held - out);
        self.line.swap(input + self.held * self.feedback);
        out
    }
}

/// A Schroeder all-pass filter.
#[derive(Clone, Debug)]
struct Allpass {
    line: Line,
}

impl Allpass {
    fn run(&mut self, input: f32) -> f32 {
        assert!(self.line.length >= 1, "a delay");
        assert!(input.is_finite(), "a finite input");
        let delayed = self.line.buffer[self.line.position];
        self.line.swap(input + delayed * ALLPASS_GAIN);
        delayed - input * ALLPASS_GAIN
    }
}

/// One side (left or right) of the reverb.
#[derive(Clone, Debug)]
struct Side {
    combs: [Comb; COMBS],
    allpasses: [Allpass; ALLPASSES],
}

impl Side {
    #[allow(clippy::large_stack_arrays, reason = "built once a song, then boxed")]
    fn new(extra: u32, rate: u32, seconds: f32, damping: f32) -> Side {
        assert!(seconds > 0.0 && damping >= 0.0, "a time and a damping");
        assert!(extra <= SPREAD, "the spread of one side");
        let comb = |n: usize| {
            let line = Line::new(COMB_DELAYS[n] + extra, rate);
            // 60 dB down in `seconds`: 10 ^ (-3 × delay / (seconds × rate)).
            let loops = line.length as f32 / (seconds * rate as f32);
            let feedback = exp2(-3.0 * core::f32::consts::LOG2_10 * loops).min(0.995);
            Comb { line, feedback, damping, held: 0.0 }
        };
        let allpass = |n: usize| Allpass { line: Line::new(ALLPASS_DELAYS[n] + extra, rate) };
        Side { combs: [comb(0), comb(1), comb(2), comb(3)], allpasses: [allpass(0), allpass(1)] }
    }

    fn run(&mut self, input: f32) -> f32 {
        assert!(input.is_finite(), "a finite input");
        assert!(self.combs.len() == COMBS && self.allpasses.len() == ALLPASSES, "the filters");
        let mut sum = 0.0;
        for comb in &mut self.combs {
            sum += comb.run(input * COMB_INPUT);
        }
        for allpass in &mut self.allpasses {
            sum = allpass.run(sum);
        }
        sum
    }
}

/// A song's reverb: set by its four `dbmusic` values, applied to its stereo output.
#[derive(Clone, Debug)]
pub struct Reverb {
    left: Side,
    right: Side,
    input_gain: f32,
    mix: f32,
}

/// Decibels as a ratio of amplitude.
fn amplitude(decibels: f32) -> f32 {
    assert!((-96.0..=0.0).contains(&decibels), "an attenuation");
    assert!(decibels.is_finite(), "a number");
    exp2(decibels * DECIBELS_TO_LOG2)
}

/// `value` held to `low..=high`; a value that is not a number (a damaged record) is held to
/// `low`, where `f32::clamp` would pass it on.
fn held(value: f32, low: f32, high: f32) -> f32 {
    assert!(low <= high, "a range");
    if value.is_nan() { low } else { value.clamp(low, high) }
}

impl Reverb {
    /// The reverb of `SetReverbStyle(input_gain_decibels, high_frequency_ratio, mix_decibels,
    /// time_milliseconds)` at `rate` frames a second (8,000 to 48,000). The ratio (0 to 1,
    /// the high frequencies' reverb time over the mid band's) sets the damping, and values out
    /// of the effect's ranges are held to them.
    pub fn new(
        input_gain_decibels: f32,
        high_frequency_ratio: f32,
        mix_decibels: f32,
        time_milliseconds: f32,
        rate: u32,
    ) -> Reverb {
        assert!((8_000..=48_000).contains(&rate), "a rate the delay lines fit");
        let seconds = held(time_milliseconds, TIME_RANGE.0, TIME_RANGE.1) / 1000.0;
        let ratio = held(high_frequency_ratio, 0.001, 0.999);
        // A shorter high-frequency time darkens the tail: the comb's loop low-pass pole.
        let damping = (1.0 - ratio) * 0.4;
        let reverb = Reverb {
            left: Side::new(0, rate, seconds, damping),
            right: Side::new(SPREAD, rate, seconds, damping),
            input_gain: amplitude(held(input_gain_decibels, -96.0, 0.0)),
            mix: amplitude(held(mix_decibels, -96.0, 0.0)),
        };
        assert!(reverb.mix <= 1.0 && reverb.input_gain <= 1.0, "an effect only attenuates");
        assert!(reverb.left.combs[0].feedback < 1.0, "a tail that dies");
        reverb
    }

    /// Adds the reverb to interleaved stereo `frames` in place, clipping to 16 bits.
    pub fn process(&mut self, frames: &mut [i16]) {
        assert_eq!(frames.len() % 2, 0, "whole stereo frames");
        for pair in frames.chunks_exact_mut(2) {
            let (dry_left, dry_right) = (f32::from(pair[0]), f32::from(pair[1]));
            // Both sides hear the mono sum, so the tails differ only by their delays.
            let input = (dry_left + dry_right) * 0.5 * self.input_gain;
            let wet_left = self.left.run(input) * self.mix;
            let wet_right = self.right.run(input) * self.mix;
            #[allow(clippy::cast_possible_truncation, reason = "clamped to 16 bits")]
            {
                pair[0] = (dry_left + wet_left).clamp(-32_768.0, 32_767.0) as i16;
                pair[1] = (dry_right + wet_right).clamp(-32_768.0, 32_767.0) as i16;
            }
        }
        assert!(self.mix > 0.0, "a mix");
        assert!(self.left.combs[0].line.position < LINE_MAX, "inside the line");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::Reverb;
    use std::vec;

    /// A click rings on after it ends, a longer reverb time rings longer, and no input gives
    /// silence; the same input twice gives the same output.
    #[test]
    fn a_click_rings_on() {
        let tail = |milliseconds: f32| {
            let mut reverb = Reverb::new(0.0, 0.3, -8.0, milliseconds, 44_100);
            let mut frames = vec![0i16; 2 * 44_100 * 2];
            frames[0] = 20_000;
            frames[1] = 20_000;
            reverb.process(&mut frames);
            let late: i64 = frames[2 * 44_100..].iter().map(|s| i64::from(s.unsigned_abs())).sum();
            (frames, late)
        };
        let (short, short_late) = tail(400.0);
        let (long, long_late) = tail(2800.0);
        assert!(short[2000..4000].iter().any(|s| *s != 0), "a tail follows the click");
        assert!(long_late > short_late * 3, "longer rings longer ({long_late} v {short_late})");
        assert_eq!(long, tail(2800.0).0, "deterministic");
        let mut quiet = vec![0i16; 4000];
        Reverb::new(0.0, 0.3, -8.0, 2000.0, 44_100).process(&mut quiet);
        assert!(quiet.iter().all(|s| *s == 0), "silence in, silence out");
    }

    /// Values a damaged record could hold (not numbers, infinite, far out of range) and rates
    /// at both ends of the range build a reverb that processes full-scale noise and stays in
    /// 16 bits and deterministic.
    #[test]
    fn damaged_values_are_held() {
        let values = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1e30, 1e30, 0.0, -96.0, 1.0];
        for (n, rate) in [8_000u32, 22_050, 44_100, 48_000].into_iter().enumerate() {
            for a in values {
                for b in [f32::NAN, 0.0, 1.0, -5.0, 2.0] {
                    for c in [f32::NAN, -200.0, 0.0] {
                        for d in [f32::NAN, f32::INFINITY, 0.0, 3000.0, 1e9] {
                            let mut reverb = Reverb::new(a, b, c, d, rate);
                            let mut frames = vec![0i16; 2 * 600];
                            for (i, f) in frames.iter_mut().enumerate() {
                                *f = if (i / 2 + n) % 2 == 0 { i16::MAX } else { i16::MIN };
                            }
                            let mut again = frames.clone();
                            reverb.process(&mut frames);
                            Reverb::new(a, b, c, d, rate).process(&mut again);
                            assert_eq!(frames, again, "deterministic");
                        }
                    }
                }
            }
        }
    }

    /// An empty buffer is fine; the state carries across calls the same as one long call.
    #[test]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        reason = "a test generator's numbers"
    )]
    fn blocks_equal_one_run() {
        let input: vec::Vec<i16> =
            (0..2000i32).map(|n| ((n * 37) % 20_000 - 10_000) as i16).collect();
        let mut whole = input.clone();
        Reverb::new(-3.0, 0.4, -6.0, 1500.0, 44_100).process(&mut whole);
        let mut parts = input;
        let mut reverb = Reverb::new(-3.0, 0.4, -6.0, 1500.0, 44_100);
        reverb.process(&mut []);
        for chunk in parts.chunks_mut(222) {
            reverb.process(chunk);
        }
        assert_eq!(whole, parts);
    }

    /// The wet level follows the mix: at -9 dB the first echo is below the click, and the
    /// output never wraps.
    #[test]
    fn the_mix_sets_the_level() {
        let mut reverb = Reverb::new(0.0, 0.3, -9.0, 2000.0, 44_100);
        let mut frames = vec![0i16; 2 * 8000];
        frames[0] = 30_000;
        frames[1] = 30_000;
        reverb.process(&mut frames);
        let echo = frames[2..].iter().map(|s| i32::from(*s).abs()).max().unwrap();
        assert!(echo > 0 && echo < 30_000, "an echo below the click ({echo})");
        assert!(frames[0] >= 29_999, "the dry click leads");
    }
}
