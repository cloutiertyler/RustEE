//! The audio codec, the real FFT variant the game's movies use: a transform codec whose blocks
//! each hold one window of frequency coefficients, turned into samples by an inverse real
//! Fourier transform and cross-faded into the previous block over a sixteenth of the window.
//!
//! The window is 2,048 samples at 44,100 Hz (1,024 below, 512 below 22,050), doubled for
//! stereo, whose two channels are coded together as one interleaved signal at twice the rate.
//! A block codes the window's first two coefficients (the constant and the highest frequency)
//! as floats, then a quantizer for each band of the critical-band scale (an exponential table
//! of 96 steps of about 0.66 dB), then the rest in runs of 8 coefficients (or a run length
//! from a table) at one bit width each, every nonzero value with a sign. A block ends on a
//! 32-bit boundary, and a packet holds as many as its bytes do after a 32-bit sample count.
//!
//! Single precision with only additions, multiplications and divisions at run time (the
//! tables come from series in double precision), so one stream gives one output everywhere.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "bit fields of known width, and samples rounded to 16 bits"
)]

use crate::bits::Bits;
use crate::tables::{AUDIO_RUNS, CRITICAL_FREQUENCIES};
use crate::{Error, Track};

/// The longest window: 2,048 samples at 44,100 Hz, doubled for stereo.
pub const WINDOW_MAX: usize = 4096;
/// The quantizer table's steps.
const STEPS: usize = 96;
/// The most bands: the critical bands up to half the rate, at most 25.
const BANDS_MAX: usize = 25;

/// `cos` and `sin` of `2 pi k / n` by their series in double precision, the angle reduced.
fn turn(k: u32, n: u32) -> (f64, f64) {
    assert!(n > 0 && k < n);
    assert!(n <= WINDOW_MAX as u32, "a window's turn");
    let mut fraction = f64::from(k) / f64::from(n);
    if fraction > 0.5 {
        fraction -= 1.0;
    }
    let x = 2.0 * core::f64::consts::PI * fraction;
    let (mut cosine, mut sine) = (1.0, x);
    let (mut cosine_term, mut sine_term) = (1.0, x);
    for step in 1..30 {
        let k = f64::from(step);
        cosine_term *= -x * x / ((2.0 * k - 1.0) * (2.0 * k));
        sine_term *= -x * x / ((2.0 * k) * (2.0 * k + 1.0));
        cosine += cosine_term;
        sine += sine_term;
    }
    (cosine, sine)
}

/// `e ^ x` by its series in double precision, for `x` from 0 to 16.
fn exp(x: f64) -> f64 {
    assert!((0.0..=16.0).contains(&x), "the quantizer's range");
    assert!(!x.is_nan());
    let (mut sum, mut term) = (1.0, 1.0);
    for step in 1..80 {
        term *= x / f64::from(step);
        sum += term;
    }
    sum
}

/// The square root by Newton's method.
fn sqrt(value: f64) -> f64 {
    assert!(value >= 1.0, "a window length");
    assert!(value <= 65_536.0, "a window length");
    let mut root = value;
    for _ in 0..60 {
        root = 0.5 * (root + value / root);
    }
    root
}

/// One track's decoder.
#[derive(Clone, Debug)]
pub struct Decoder {
    /// The window, and the overlap with the next block.
    window: u32,
    overlap: u32,
    /// Interleaved channels.
    channels: u32,
    /// Where each band starts, by coefficient, and the band count.
    bands: [u32; BANDS_MAX + 1],
    band_count: u32,
    /// The quantizer for each step, the overall scale folded in.
    quantizers: [f32; STEPS],
    root: f32,
    /// `cos` and `sin` of `2 pi k / window` for each `k` up to half the window.
    turns: [(f32, f32); WINDOW_MAX / 2],
    /// The previous block's tail, faded into the next block's head.
    previous: [f32; WINDOW_MAX / 16],
    first: bool,
    coefficients: [f32; WINDOW_MAX],
    /// The half-length complex transform's work.
    work: [(f32, f32); WINDOW_MAX / 2],
}

impl Decoder {
    /// A decoder for `track`; the DCT variant is not read.
    pub fn new(track: Track) -> Result<Decoder, Error> {
        if track.dct || track.rate == 0 || track.rate > 48_000 {
            return Err(Error::Unsupported);
        }
        let channels = if track.stereo { 2 } else { 1 };
        let window_bits = match track.rate {
            0..22_050 => 9,
            22_050..44_100 => 10,
            _ => 11,
        } + channels / 2;
        let window = 1u32 << window_bits;
        let rate = track.rate * channels;
        let half = rate.div_ceil(2);
        let mut band_count = 1;
        while band_count < BANDS_MAX as u32 && half > CRITICAL_FREQUENCIES[band_count as usize - 1]
        {
            band_count += 1;
        }
        let mut bands = [0; BANDS_MAX + 1];
        bands[0] = 2;
        for band in 1..band_count as usize {
            bands[band] = (CRITICAL_FREQUENCIES[band - 1] * window / half) & !1;
        }
        bands[band_count as usize] = window;
        let root = 2.0 / (sqrt(f64::from(window)) * 32768.0);
        let mut quantizers = [0.0; STEPS];
        for (step, quantizer) in quantizers.iter_mut().enumerate() {
            // Steps of 0.0664 in log10, which is the constant over log10(e).
            *quantizer = (exp(step as f64 * 0.152_891_647_872_219_54) * root) as f32;
        }
        let mut turns = [(0.0, 0.0); WINDOW_MAX / 2];
        for (k, slot) in turns.iter_mut().enumerate().take(window as usize / 2) {
            let (cosine, sine) = turn(k as u32, window);
            *slot = (cosine as f32, sine as f32);
        }
        assert!(bands[..=band_count as usize].is_sorted(), "bands ascend");
        assert!(window as usize <= WINDOW_MAX);
        Ok(Decoder {
            window,
            overlap: window / 16,
            channels,
            bands,
            band_count,
            quantizers,
            root: root as f32,
            turns,
            previous: [0.0; WINDOW_MAX / 16],
            first: true,
            coefficients: [0.0; WINDOW_MAX],
            work: [(0.0, 0.0); WINDOW_MAX / 2],
        })
    }

    /// Interleaved samples each block gives.
    pub fn block_samples(&self) -> u32 {
        assert!(self.window.is_power_of_two() && self.window as usize <= WINDOW_MAX);
        assert!(self.overlap * 16 == self.window, "the overlap is a sixteenth");
        self.window - self.overlap
    }

    /// The channels the samples interleave.
    pub fn channels(&self) -> u32 {
        assert!(self.channels == 1 || self.channels == 2);
        assert!(self.window >= 512 << (self.channels - 1), "stereo doubles the window");
        self.channels
    }

    /// Decodes one packet into `out` as interleaved 16-bit samples, returning how many were
    /// written. Refuses a packet whose blocks do not fit `out`.
    pub fn decode(&mut self, packet: &[u8], out: &mut [i16]) -> Result<u32, Error> {
        let mut bits = Bits::new(packet);
        // The packet's decoded size, which the blocks themselves give.
        bits.skip(32);
        let mut written = 0usize;
        let block = self.block_samples() as usize;
        while bits.left() > 0 {
            self.decode_block(&mut bits);
            bits.align_32();
            if bits.overrun() {
                break;
            }
            let target = out.get_mut(written..written + block).ok_or(Error::Corrupt)?;
            for (sample, value) in target.iter_mut().zip(&self.coefficients[..block]) {
                let scaled = value * 32768.0;
                let rounded = if scaled < 0.0 { scaled - 0.5 } else { scaled + 0.5 };
                *sample = rounded.clamp(-32768.0, 32767.0) as i16;
            }
            written += block;
        }
        assert!(written <= out.len());
        assert!(written % block == 0, "whole blocks");
        Ok(written as u32)
    }

    /// A float as the blocks code it: a 5-bit exponent, a 23-bit mantissa, a sign.
    fn float(bits: &mut Bits) -> f32 {
        let exponent = bits.read(5) as i32 - 23;
        let mut value = bits.read(23) as f32;
        assert!((-23..=8).contains(&exponent), "five bits less 23");
        assert!(value < 8_388_608.0, "a 23-bit mantissa is exact");
        let factor = if exponent < 0 { 0.5 } else { 2.0 };
        for _ in 0..exponent.unsigned_abs() {
            value *= factor;
        }
        if bits.flag() { -value } else { value }
    }

    /// Decodes one block into the first `block_samples` of `coefficients`.
    fn decode_block(&mut self, bits: &mut Bits) {
        let window = self.window as usize;
        self.coefficients[0] = Self::float(bits) * self.root;
        self.coefficients[1] = Self::float(bits) * self.root;
        let mut quantizers = [0.0f32; BANDS_MAX];
        for quantizer in quantizers.iter_mut().take(self.band_count as usize) {
            *quantizer = self.quantizers[(bits.read(8) as usize).min(STEPS - 1)];
        }
        let mut band = 0;
        let mut quantizer = quantizers[0];
        let mut at = 2usize;
        while at < window {
            let run =
                if bits.flag() { usize::from(AUDIO_RUNS[bits.read(4) as usize]) * 8 } else { 8 };
            let end = (at + run).min(window);
            let width = bits.read(4);
            if width == 0 {
                self.coefficients[at..end].fill(0.0);
                at = end;
                while (self.bands[band] as usize) < at {
                    quantizer = quantizers[band];
                    band += 1;
                }
                continue;
            }
            while at < end {
                if self.bands[band] as usize == at {
                    quantizer = quantizers[band];
                    band += 1;
                }
                let magnitude = bits.read(width);
                self.coefficients[at] = if magnitude == 0 {
                    0.0
                } else {
                    let value = quantizer * magnitude as f32;
                    if bits.flag() { -value } else { value }
                };
                at += 1;
            }
        }
        assert!(band <= self.band_count as usize);
        assert!(at == window, "the coefficients fill the window");
        self.inverse();
        self.cross_fade();
    }

    /// Fades the previous block's tail into this block's head and keeps this block's tail.
    fn cross_fade(&mut self) {
        let (window, overlap) = (self.window as usize, self.overlap as usize);
        assert!(overlap <= self.previous.len(), "the tail fits its buffer");
        assert!(window <= self.coefficients.len());
        if !self.first {
            let count = overlap as f32;
            for (k, (sample, previous)) in
                self.coefficients[..overlap].iter_mut().zip(&self.previous).enumerate()
            {
                let weight = k as f32;
                *sample = (previous * (count - weight) + *sample * weight) / count;
            }
        }
        self.previous[..overlap].copy_from_slice(&self.coefficients[window - overlap..window]);
        self.first = false;
    }

    /// The inverse real transform of the window in place: the coefficients hold the constant
    /// term, the highest frequency's (both real), then each frequency's real and imaginary
    /// parts; the result is half the sum over the Hermitian spectrum. Computed through a complex
    /// transform of half the length on the even and odd samples.
    fn inverse(&mut self) {
        let window = self.window as usize;
        let half = window / 2;
        assert!(window.is_power_of_two() && window <= WINDOW_MAX);
        assert!(half <= self.turns.len() && half <= self.work.len());
        let x = &self.coefficients;
        let spectrum = |k: usize| -> (f32, f32) {
            match k {
                0 => (x[0], 0.0),
                _ if k == half => (x[1], 0.0),
                _ => (x[2 * k], x[2 * k + 1]),
            }
        };
        for k in 0..half {
            let (a_re, a_im) = spectrum(k);
            let (b_re, b_im) = spectrum(half - k);
            // E = X[k] + conj(X[half - k]); O = (X[k] - conj(X[half - k])) e^(-2 pi i k / n).
            let (even_re, even_im) = (a_re + b_re, a_im - b_im);
            let (d_re, d_im) = (a_re - b_re, a_im + b_im);
            let (cosine, sine) = self.turns[k];
            let (odd_re, odd_im) = (d_re * cosine + d_im * sine, d_im * cosine - d_re * sine);
            self.work[k] = (0.5 * (even_re - odd_im), 0.5 * (even_im + odd_re));
        }
        self.complex(half);
        for (r, (re, im)) in self.work[..half].iter().enumerate() {
            self.coefficients[2 * r] = *re;
            self.coefficients[2 * r + 1] = *im;
        }
    }

    /// The complex transform `z[r] = sum Z[k] e^(-2 pi i k r / length)` of `work` in place,
    /// radix 2.
    fn complex(&mut self, length: usize) {
        assert!(length.is_power_of_two() && length <= WINDOW_MAX / 2);
        assert!(2 * length == self.window as usize, "half the window, sharing its turns");
        let bits = length.trailing_zeros();
        for index in 0..length {
            let reversed = index.reverse_bits() >> (usize::BITS - bits);
            if bits > 0 && reversed > index {
                self.work.swap(index, reversed);
            }
        }
        let stride_base = self.window as usize / length;
        let mut size = 2;
        while size <= length {
            let step = stride_base * (length / size);
            for start in (0..length).step_by(size) {
                for k in 0..size / 2 {
                    let (cosine, sine) = self.turns[k * step];
                    let (w_re, w_im) = (cosine, -sine);
                    let (b_re, b_im) = self.work[start + k + size / 2];
                    let (t_re, t_im) = (b_re * w_re - b_im * w_im, b_re * w_im + b_im * w_re);
                    let (a_re, a_im) = self.work[start + k];
                    self.work[start + k] = (a_re + t_re, a_im + t_im);
                    self.work[start + k + size / 2] = (a_re - t_re, a_im - t_im);
                }
            }
            size *= 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The series agree with the known values.
    #[test]
    fn the_series_are_accurate() {
        let (cosine, sine) = turn(1, 8);
        assert!((cosine - core::f64::consts::FRAC_1_SQRT_2).abs() < 1e-15);
        assert!((sine - core::f64::consts::FRAC_1_SQRT_2).abs() < 1e-15);
        assert!((exp(1.0) - core::f64::consts::E).abs() < 1e-15);
        assert!((sqrt(4096.0) - 64.0).abs() < 1e-12);
    }

    /// A single cosine in the spectrum comes back as a cosine: bin 3 of a 4,096 window,
    /// half its amplitude in each half of the Hermitian pair.
    #[test]
    fn the_inverse_transform_makes_a_cosine() {
        let track = Track { rate: 44_100, stereo: true, dct: false, id: 0 };
        let mut decoder = Decoder::new(track).expect("a decoder");
        assert_eq!(decoder.window, 4096);
        decoder.coefficients.fill(0.0);
        decoder.coefficients[6] = 1.0;
        decoder.inverse();
        for m in [0usize, 1, 100, 1000, 4095] {
            let (expected, _) = turn((3 * m % 4096) as u32, 4096);
            let got = f64::from(decoder.coefficients[m]);
            assert!((got - expected).abs() < 1e-4, "{m}: {got} {expected}");
        }
    }
}
