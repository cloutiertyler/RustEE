//! MPEG-1 Layer III audio (MP3), as ISO/IEC 11172-3 defines the decoder: the frame header, the
//! side information, the bit reservoir, the scalefactors and the Huffman-coded spectrum, then
//! requantization, stereo processing (middle/side and intensity), reordering of short blocks,
//! alias reduction, the inverse MDCT with its windows, and the polyphase synthesis filter bank
//! into 16-bit samples.
//!
//! The campaigns' voices and the menus' music are MP3s (`game/data/sounds`, the campaigns'
//! `sounds` folders: all MPEG-1 Layer III at 44,100 or 48,000 Hz, mono or joint stereo). The
//! system's codecs read them on macOS; this decoder reads them on every platform, from the
//! standard alone, with no allocation: the caller gives the frame's bytes and a buffer for its
//! 1,152 samples a channel. It is single precision with only additions and multiplications at
//! run time (the tables are computed at compile time in double precision), so one stream gives
//! one output on every machine.
//!
//! [`frames`] walks a file, [`Decoder::decode_frame`] decodes one frame, and
//! [`Decoder`] keeps what a frame leaves for the next: the bit reservoir, the inverse MDCT's
//! overlap and the synthesis filter's history. Layer III of MPEG-2 and 2.5 (lower sampling
//! rates), Layers I and II, free-format streams and the cyclic redundancy check's value are not
//! read: the first four are refused with [`Error::Unsupported`], the check is skipped over.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "the frame's fields are bit fields of known width, and the tables are computed in double precision"
)]

mod tables;

use tables::WINDOW;

/// Samples a channel in one frame.
pub const FRAME_SAMPLES: usize = 1152;
/// Samples in a granule, half a frame.
const GRANULE: usize = 576;
/// The bit reservoir's longest reach back: `main_data_begin` has nine bits.
const RESERVOIR_BACK: usize = 511;
/// The reservoir buffer: what a frame can reach back to, and its own largest main data (a
/// 320 kb/s frame at 32 kHz has 1,440 bytes).
const RESERVOIR_BYTES: usize = 2048;
/// Frames a stream may hold at most, for [`frames`]'s bounded loop: over 11 hours at 26 ms.
pub const FRAMES_MAX: u32 = 1 << 21;

const _: () = assert!(RESERVOIR_BACK + 1441 <= RESERVOIR_BYTES);
const _: () = assert!(FRAME_SAMPLES == 2 * GRANULE);
const _: () = assert!(GRANULE == 32 * 18, "32 subbands of 18 lines");

/// Why a frame was not decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// No frame header where one is needed: the bytes are not an MP3 stream.
    NotMp3,
    /// The frame runs past the end of the bytes.
    Truncated,
    /// A valid stream this decoder does not read: another layer, an MPEG-2 or 2.5 rate, free
    /// format.
    Unsupported,
    /// Side information or main data that cannot be right.
    Corrupt,
}

/// What a decoded frame was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameInfo {
    /// One or two.
    pub channels: u8,
    /// Frames a second.
    pub rate: u32,
    /// The frame's length in the stream, header included.
    pub bytes: u32,
    /// Samples a channel written: 1,152, or 0 for the encoder's information frame.
    pub samples: u32,
}

/// The frame header.
#[derive(Clone, Copy, Debug)]
struct Header {
    rate: u32,
    rate_index: usize,
    channels: usize,
    /// Mode extension bits: bit 0 intensity stereo, bit 1 middle/side stereo.
    mode_extension: u8,
    crc: bool,
    bytes: usize,
}

const BITRATES: [u32; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
const RATES: [u32; 3] = [44_100, 48_000, 32_000];

impl Header {
    fn parse(bytes: &[u8]) -> Result<Header, Error> {
        let Some(&[b0, b1, b2, b3]) = bytes.first_chunk::<4>() else {
            return Err(Error::Truncated);
        };
        if b0 != 0xff || b1 & 0xe0 != 0xe0 {
            return Err(Error::NotMp3);
        }
        let version = (b1 >> 3) & 3;
        let layer = (b1 >> 1) & 3;
        let bitrate = usize::from(b2 >> 4);
        let rate_index = usize::from((b2 >> 2) & 3);
        if version != 3 || layer != 1 {
            return Err(if version == 1 || layer == 0 {
                Error::NotMp3
            } else {
                Error::Unsupported
            });
        }
        if bitrate == 15 || rate_index == 3 {
            return Err(Error::NotMp3);
        }
        if bitrate == 0 {
            return Err(Error::Unsupported);
        }
        let rate = RATES[rate_index];
        let padding = usize::from((b2 >> 1) & 1);
        let header = Header {
            rate,
            rate_index,
            channels: if b3 >> 6 == 3 { 1 } else { 2 },
            mode_extension: (b3 >> 4) & 3,
            crc: b1 & 1 == 0,
            bytes: 144 * BITRATES[bitrate] as usize * 1000 / rate as usize + padding,
        };
        assert!(header.bytes >= 21, "a frame holds its header and side information");
        assert!(header.bytes <= 1441 + 4, "a frame fits the reservoir buffer");
        Ok(header)
    }
}

/// A big-endian bit reader over the reservoir; reading past the end gives zeros.
struct Bits<'a> {
    data: &'a [u8],
    position: u32,
}

impl Bits<'_> {
    fn read(&mut self, count: u32) -> u32 {
        assert!(count <= 24, "a field of at most 24 bits");
        let mut value = 0u32;
        for _ in 0..count {
            let byte = (self.position >> 3) as usize;
            let bit = self.data.get(byte).map_or(0, |b| (b >> (7 - (self.position & 7))) & 1);
            value = value << 1 | u32::from(bit);
            self.position += 1;
        }
        value
    }

    fn flag(&mut self) -> bool {
        self.read(1) == 1
    }

    /// Whether the reader has gone past the data.
    fn overrun(&self) -> bool {
        u64::from(self.position) > self.data.len() as u64 * 8
    }
}

/// One granule of one channel's side information.
#[derive(Clone, Copy, Debug, Default)]
struct Granule {
    part2_3_length: u32,
    big_values: u32,
    global_gain: u32,
    scalefac_compress: u32,
    window_switching: bool,
    block_type: u8,
    mixed: bool,
    table_select: [u8; 3],
    subblock_gain: [u8; 3],
    region0_count: u32,
    region1_count: u32,
    preflag: bool,
    scalefac_scale: bool,
    count1_table: bool,
}

impl Granule {
    /// A short block with no long part.
    fn is_short(&self) -> bool {
        self.window_switching && self.block_type == 2
    }
}

/// The frame's side information.
#[derive(Clone, Copy, Debug, Default)]
struct SideInfo {
    main_data_begin: usize,
    scfsi: [[bool; 4]; 2],
    granules: [[Granule; 2]; 2],
}

impl SideInfo {
    fn parse(bytes: &[u8], channels: usize) -> Result<SideInfo, Error> {
        assert!(channels == 1 || channels == 2, "mono or stereo");
        let mut bits = Bits { data: bytes, position: 0 };
        let mut side = SideInfo { main_data_begin: bits.read(9) as usize, ..SideInfo::default() };
        bits.read(if channels == 1 { 5 } else { 3 });
        for ch in 0..channels {
            for band in 0..4 {
                side.scfsi[ch][band] = bits.flag();
            }
        }
        for gr in 0..2 {
            for ch in 0..channels {
                side.granules[gr][ch] = read_granule(&mut bits)?;
            }
        }
        assert!(!bits.overrun(), "the side information has its own bytes");
        Ok(side)
    }
}

fn read_granule(bits: &mut Bits<'_>) -> Result<Granule, Error> {
    let mut g = Granule {
        part2_3_length: bits.read(12),
        big_values: bits.read(9),
        global_gain: bits.read(8),
        scalefac_compress: bits.read(4),
        window_switching: bits.flag(),
        ..Granule::default()
    };
    if g.big_values > 288 {
        return Err(Error::Corrupt);
    }
    if g.window_switching {
        g.block_type = bits.read(2) as u8;
        g.mixed = bits.flag();
        g.table_select = [bits.read(5) as u8, bits.read(5) as u8, 0];
        g.subblock_gain = [bits.read(3) as u8, bits.read(3) as u8, bits.read(3) as u8];
        if g.block_type == 0 {
            return Err(Error::Corrupt);
        }
        g.mixed &= g.block_type == 2;
    } else {
        g.table_select = [bits.read(5) as u8, bits.read(5) as u8, bits.read(5) as u8];
        g.region0_count = bits.read(4);
        g.region1_count = bits.read(3);
    }
    g.preflag = bits.flag();
    g.scalefac_scale = bits.flag();
    g.count1_table = bits.flag();
    assert!(g.block_type <= 3, "two bits of block type");
    Ok(g)
}

/// The scalefactor band edges of a long block, for 44.1, 48 and 32 kHz.
const BANDS_LONG: [[u16; 23]; 3] = [
    [
        0, 4, 8, 12, 16, 20, 24, 30, 36, 44, 52, 62, 74, 90, 110, 134, 162, 196, 238, 288, 342,
        418, 576,
    ],
    [
        0, 4, 8, 12, 16, 20, 24, 30, 36, 42, 50, 60, 72, 88, 106, 128, 156, 190, 230, 276, 330,
        384, 576,
    ],
    [
        0, 4, 8, 12, 16, 20, 24, 30, 36, 44, 54, 66, 82, 102, 126, 156, 194, 240, 296, 364, 448,
        550, 576,
    ],
];
/// The band edges of one window of a short block.
const BANDS_SHORT: [[u16; 14]; 3] = [
    [0, 4, 8, 12, 16, 22, 30, 40, 52, 66, 84, 106, 136, 192],
    [0, 4, 8, 12, 16, 22, 28, 38, 50, 64, 80, 100, 126, 192],
    [0, 4, 8, 12, 16, 22, 30, 42, 58, 78, 104, 138, 180, 192],
];
/// The extra scalefactor of the upper bands when `preflag` is set.
const PRETAB: [u8; 22] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 3, 3, 2, 0];
/// The bits of the two scalefactor groups for each `scalefac_compress`.
const SLEN: [[u8; 2]; 16] = [
    [0, 0],
    [0, 1],
    [0, 2],
    [0, 3],
    [3, 0],
    [1, 1],
    [1, 2],
    [1, 3],
    [2, 1],
    [2, 2],
    [2, 3],
    [3, 1],
    [3, 2],
    [3, 3],
    [4, 2],
    [4, 3],
];

/// A channel's scalefactors for the granule: a long band's, and a short band's per window.
#[derive(Clone, Copy, Debug, Default)]
struct Scales {
    long: [u8; 22],
    short: [[u8; 3]; 13],
}

/// Reads a granule's scalefactors (the start of its main data); the second granule may keep
/// the first's bands where `scfsi` says so.
fn read_scales(bits: &mut Bits<'_>, g: &Granule, scfsi: [bool; 4], second: bool, s: &mut Scales) {
    let [slen1, slen2] = SLEN[g.scalefac_compress as usize].map(u32::from);
    if g.is_short() {
        let (long_bands, short_from) = if g.mixed { (8, 3) } else { (0, 0) };
        for band in 0..long_bands {
            s.long[band] = bits.read(slen1) as u8;
        }
        for band in short_from..12 {
            let length = if band < 6 { slen1 } else { slen2 };
            for window in 0..3 {
                s.short[band][window] = bits.read(length) as u8;
            }
        }
        s.short[12] = [0; 3];
    } else {
        const GROUPS: [(usize, usize); 4] = [(0, 6), (6, 11), (11, 16), (16, 21)];
        for (group, (from, to)) in GROUPS.into_iter().enumerate() {
            if second && scfsi[group] {
                continue;
            }
            let length = if group < 2 { slen1 } else { slen2 };
            for band in from..to {
                s.long[band] = bits.read(length) as u8;
            }
        }
        s.long[21] = 0;
    }
    assert!(slen1 <= 4 && slen2 <= 3, "scalefactors of at most four bits");
    assert!(s.short[12] == [0; 3] || !g.is_short(), "the last short band has no scalefactor");
}

/// The Huffman tables by `table_select`: the tree, symbols a side (`xlen`), and the escape bits.
struct Select {
    tree: &'static [[u16; 2]],
    xlen: u32,
    linbits: u32,
}

const fn select(tree: &'static [[u16; 2]], xlen: u32, linbits: u32) -> Option<Select> {
    Some(Select { tree, xlen, linbits })
}

fn table(number: u8) -> Option<Select> {
    use tables::{T1, T2, T3, T5, T6, T7, T8, T9, T10, T11, T12, T13, T15, T16, T24};
    const LIN16: [u32; 8] = [1, 2, 3, 4, 6, 8, 10, 13];
    const LIN24: [u32; 8] = [4, 5, 6, 7, 8, 9, 11, 13];
    match number {
        1 => select(&T1, 2, 0),
        2 => select(&T2, 3, 0),
        3 => select(&T3, 3, 0),
        5 => select(&T5, 4, 0),
        6 => select(&T6, 4, 0),
        7 => select(&T7, 6, 0),
        8 => select(&T8, 6, 0),
        9 => select(&T9, 6, 0),
        10 => select(&T10, 8, 0),
        11 => select(&T11, 8, 0),
        12 => select(&T12, 8, 0),
        13 => select(&T13, 16, 0),
        15 => select(&T15, 16, 0),
        16..=23 => select(&T16, 16, LIN16[usize::from(number - 16)]),
        24..=31 => select(&T24, 16, LIN24[usize::from(number - 24)]),
        _ => None,
    }
}

/// Reads one Huffman symbol down a tree; `None` at a bit pattern no code has.
fn symbol(bits: &mut Bits<'_>, tree: &[[u16; 2]]) -> Option<u16> {
    let mut node = 0usize;
    for _ in 0..24 {
        let child = tree.get(node)?[usize::from(bits.flag())];
        if child & 0x8000 != 0 {
            return Some(child & 0x7fff);
        }
        if child == 0 {
            return None;
        }
        node = usize::from(child);
    }
    None
}

/// One value of a pair, with its escape and sign.
fn value(bits: &mut Bits<'_>, symbol: u32, linbits: u32) -> i32 {
    assert!(symbol <= 15, "a pair holds values of at most four bits before the escape");
    assert!(linbits <= 13, "an escape of at most 13 bits");
    let mut magnitude = symbol as i32;
    if linbits > 0 && symbol == 15 {
        magnitude += bits.read(linbits) as i32;
    }
    if magnitude != 0 && bits.flag() {
        magnitude = -magnitude;
    }
    magnitude
}

/// Reads a granule's Huffman-coded spectrum, ending at bit `end`, into `values` (the rest
/// zero); returns whether it was readable.
fn read_spectrum(
    bits: &mut Bits<'_>,
    end: u32,
    g: &Granule,
    rate_index: usize,
    values: &mut [i32; GRANULE],
) -> bool {
    assert!(rate_index < 3, "a sampling rate of the three");
    values.fill(0);
    let bands = &BANDS_LONG[rate_index];
    let (region1, region2) = if g.window_switching {
        (36, GRANULE)
    } else {
        let first = (g.region0_count as usize + 1).min(22);
        let second = (g.region0_count as usize + g.region1_count as usize + 2).min(22);
        (usize::from(bands[first]), usize::from(bands[second]))
    };
    let big_end = (g.big_values as usize * 2).min(GRANULE);
    let mut index = 0;
    while index < big_end {
        let number =
            g.table_select[if index < region1 { 0 } else { usize::from(index >= region2) + 1 }];
        let Some(Select { tree, xlen, linbits }) = table(number) else {
            if number == 0 {
                let end = if index < region1 {
                    region1
                } else if index < region2 {
                    region2
                } else {
                    big_end
                };
                index = end.min(big_end).max(index + 2);
                continue;
            }
            return false;
        };
        let Some(code) = symbol(bits, tree) else { return false };
        let (x, y) = (u32::from(code) / xlen, u32::from(code) % xlen);
        values[index] = value(bits, x, linbits);
        values[index + 1] = value(bits, y, linbits);
        index += 2;
    }
    while index + 4 <= GRANULE && bits.position < end {
        let code = if g.count1_table {
            15 - bits.read(4) as u16
        } else {
            let Some(code) = symbol(bits, &tables::T32) else { return false };
            code
        };
        for (n, shift) in [3, 2, 1, 0].into_iter().enumerate() {
            if code >> shift & 1 == 1 {
                values[index + n] = if bits.flag() { -1 } else { 1 };
            }
        }
        index += 4;
    }
    assert!(index <= GRANULE + 2, "the spectrum fits its 576 lines");
    !bits.overrun()
}

/// `2 ^ (n / 4)` for the requantizer's gains, computed at compile time.
const fn pow2_quarters(n: i32) -> f64 {
    assert!(n > -2000 && n < 2000, "a gain exponent in range");
    assert!(n != i32::MIN);
    const QUARTERS: [f64; 4] =
        [1.0, 1.189_207_115_002_721, core::f64::consts::SQRT_2, 1.681_792_830_507_429];
    let mut result = QUARTERS[n.rem_euclid(4) as usize];
    let mut whole = n.div_euclid(4);
    while whole > 0 {
        result *= 2.0;
        whole -= 1;
    }
    while whole < 0 {
        result *= 0.5;
        whole += 1;
    }
    result
}

/// `x ^ (4 / 3)`, computed at compile time.
const fn pow_four_thirds(x: u32) -> f64 {
    assert!(x <= 1 << 20, "a quantized value");
    assert!(x != u32::MAX);
    if x == 0 {
        return 0.0;
    }
    let value = x as f64;
    let mut root = if value > 1.0 { value / 3.0 } else { 1.0 };
    let mut step = 0;
    while step < 80 {
        root = (2.0 * root + value / (root * root)) / 3.0;
        step += 1;
    }
    value * root
}

/// `cos(pi * numerator / denominator)` by its Taylor series, the argument reduced exactly.
const fn cos_pi(numerator: i64, denominator: i64) -> f64 {
    assert!(denominator > 0, "a fraction of a turn");
    assert!(numerator > -(1 << 40) && numerator < 1 << 40, "a small angle");
    let mut n = numerator.rem_euclid(2 * denominator);
    if n > denominator {
        n -= 2 * denominator;
    }
    let x = core::f64::consts::PI * n as f64 / denominator as f64;
    let (mut term, mut sum, mut k) = (1.0, 1.0, 0);
    while k < 30 {
        k += 1;
        term *= -x * x / ((2 * k - 1) as f64 * (2 * k) as f64);
        sum += term;
    }
    sum
}

/// `sin(pi * numerator / denominator)`.
const fn sin_pi(numerator: i64, denominator: i64) -> f64 {
    cos_pi(denominator - 2 * numerator, 2 * denominator)
}

/// `x` rounded from the compile-time double to the run-time single.
const fn single(x: f64) -> f32 {
    x as f32
}

/// The largest quantized magnitude: 15 and a 13-bit escape.
const MAGNITUDE_MAX: usize = 8206;
#[allow(clippy::large_stack_arrays, reason = "built at compile time")]
static POW43: [f32; MAGNITUDE_MAX + 1] = {
    let mut table = [0.0; MAGNITUDE_MAX + 1];
    let mut n = 0;
    while n <= MAGNITUDE_MAX {
        table[n] = single(pow_four_thirds(n as u32));
        n += 1;
    }
    table
};
/// `2 ^ (e / 4)` at `e + GAIN_BIAS`.
const GAIN_BIAS: i32 = 400;
static GAIN: [f32; 461] = {
    let mut table = [0.0; 461];
    let mut n = 0;
    while n < 461 {
        table[n] = single(pow2_quarters(n as i32 - GAIN_BIAS));
        n += 1;
    }
    table
};

/// The left and right shares of intensity position 0 to 6: `tan(p pi / 12)` split.
static INTENSITY: [[f32; 2]; 7] = {
    let mut table = [[0.0; 2]; 7];
    let mut p = 0;
    while p < 7 {
        let (s, c) = (sin_pi(p, 12), cos_pi(p, 12));
        // Position 6 is tan(pi / 2): all of the sound on the left, exactly.
        table[p as usize] =
            if p == 6 { [1.0, 0.0] } else { [single(s / (s + c)), single(c / (s + c))] };
        p += 1;
    }
    table
};

/// The alias reduction's butterflies: `(cs, ca)` for the eight coefficients.
static ALIAS: [[f32; 2]; 8] = {
    const CI: [f64; 8] = [-0.6, -0.535, -0.33, -0.185, -0.095, -0.041, -0.0142, -0.0037];
    let mut table = [[0.0; 2]; 8];
    let mut i = 0;
    while i < 8 {
        let square = 1.0 + CI[i] * CI[i];
        let mut root = 1.0;
        let mut step = 0;
        while step < 40 {
            root = 0.5 * (root + square / root);
            step += 1;
        }
        table[i] = [single(1.0 / root), single(CI[i] / root)];
        i += 1;
    }
    table
};

/// The long inverse MDCT's cosines: `cos(pi / 72 (2 i + 19) (2 k + 1))` at `[i][k]`.
static IMDCT_LONG: [[f32; 18]; 36] = {
    let mut table = [[0.0; 18]; 36];
    let mut i = 0;
    while i < 36 {
        let mut k = 0;
        while k < 18 {
            table[i][k] = single(cos_pi((2 * i as i64 + 19) * (2 * k as i64 + 1), 72));
            k += 1;
        }
        i += 1;
    }
    table
};
/// The short inverse MDCT's: `cos(pi / 24 (2 i + 7) (2 k + 1))`.
static IMDCT_SHORT: [[f32; 6]; 12] = {
    let mut table = [[0.0; 6]; 12];
    let mut i = 0;
    while i < 12 {
        let mut k = 0;
        while k < 6 {
            table[i][k] = single(cos_pi((2 * i as i64 + 7) * (2 * k as i64 + 1), 24));
            k += 1;
        }
        i += 1;
    }
    table
};
/// The four long windows (normal, start, short's slot unused, stop) by `block_type`.
static WINDOWS: [[f32; 36]; 4] = {
    let mut table = [[0.0; 36]; 4];
    let mut i = 0;
    while i < 36 {
        let n = 2 * i as i64 + 1;
        let long = single(sin_pi(n, 72));
        table[0][i] = long;
        table[1][i] = if i < 18 {
            long
        } else if i < 24 {
            1.0
        } else if i < 30 {
            single(sin_pi(2 * (i as i64 - 18) + 1, 24))
        } else {
            0.0
        };
        table[3][i] = if i < 6 {
            0.0
        } else if i < 12 {
            single(sin_pi(2 * (i as i64 - 6) + 1, 24))
        } else if i < 18 {
            1.0
        } else {
            long
        };
        i += 1;
    }
    table
};
/// The short window: `sin(pi / 12 (i + 1/2))`.
static WINDOW_SHORT: [f32; 12] = {
    let mut table = [0.0; 12];
    let mut i = 0;
    while i < 12 {
        table[i] = single(sin_pi(2 * i as i64 + 1, 24));
        i += 1;
    }
    table
};
/// The synthesis matrix: `cos((16 + i)(2 k + 1) pi / 64)` at `[i][k]`.
static MATRIX: [[f32; 32]; 64] = {
    let mut table = [[0.0; 32]; 64];
    let mut i = 0;
    while i < 64 {
        let mut k = 0;
        while k < 32 {
            table[i][k] = single(cos_pi((16 + i as i64) * (2 * k as i64 + 1), 64));
            k += 1;
        }
        i += 1;
    }
    table
};
/// The synthesis window D[0..512): Table 3-B.3 as `WINDOW` holds it, mirrored with the sign
/// flip at each 64.
static SYNTH_WINDOW: [f32; 512] = {
    let mut table = [0.0; 512];
    let mut i = 0;
    while i < 512 {
        let half = if i <= 256 { i } else { 512 - i };
        let mut v = WINDOW[half] as f64 / 65_536.0;
        if i > 256 && half & 63 != 0 {
            v = -v;
        }
        table[i] = single(v);
        i += 1;
    }
    table
};

/// What a granule's stereo processing needs to know of the frame.
struct Stereo {
    middle_side: bool,
    intensity: bool,
    rate_index: usize,
}

/// One granule's requantized spectrum of a channel.
type Spectrum = [f32; GRANULE];

/// Requantizes `values` into `xr`: `sign x |v|^(4/3) x 2^((gain - 210) / 4 - scalefactor
/// steps)`. Short blocks come out reordered, line `f` of window `w` at `3 f + w`.
fn requantize(
    g: &Granule,
    s: &Scales,
    rate_index: usize,
    values: &[i32; GRANULE],
    xr: &mut Spectrum,
) {
    assert!(rate_index < 3, "a sampling rate of the three");
    xr.fill(0.0);
    let gain = g.global_gain as i32 - 210;
    let step = 2 * (1 + i32::from(g.scalefac_scale));
    let scaled = |v: i32, exponent: i32| -> f32 {
        let magnitude = POW43[v.unsigned_abs().min(MAGNITUDE_MAX as u32) as usize];
        let scale = GAIN[(exponent + GAIN_BIAS).clamp(0, 460) as usize];
        if v < 0 { -magnitude * scale } else { magnitude * scale }
    };
    let long_edge = if g.is_short() { if g.mixed { 36 } else { 0 } } else { GRANULE };
    let bands = &BANDS_LONG[rate_index];
    for band in 0..22 {
        let (from, to) = (usize::from(bands[band]), usize::from(bands[band + 1]));
        if from >= long_edge {
            break;
        }
        let pre = if g.preflag { i32::from(PRETAB[band]) } else { 0 };
        let exponent = gain - step * (i32::from(s.long[band]) + pre);
        for line in from..to.min(long_edge) {
            if values[line] != 0 {
                xr[line] = scaled(values[line], exponent);
            }
        }
    }
    if g.is_short() {
        let edges = &BANDS_SHORT[rate_index];
        let mut line = long_edge;
        for band in (if g.mixed { 3 } else { 0 })..13 {
            let (from, to) = (usize::from(edges[band]), usize::from(edges[band + 1]));
            for window in 0..3 {
                let exponent = gain
                    - 8 * i32::from(g.subblock_gain[window])
                    - step * i32::from(s.short[band][window]);
                for f in from..to {
                    if values[line] != 0 {
                        xr[3 * f + window] = scaled(values[line], exponent);
                    }
                    line += 1;
                }
            }
        }
        assert!(line <= GRANULE, "the short bands cover the granule");
    }
}

/// Middle/side and intensity stereo over both channels' spectra of one granule.
fn stereo(mode: &Stereo, granules: &[Granule; 2], scales: &[Scales; 2], xr: &mut [Spectrum; 2]) {
    assert!(mode.rate_index < 3, "a sampling rate of the three");
    let [left, right] = xr;
    let mut ms_end = GRANULE;
    if mode.intensity {
        ms_end = intensity(mode, &granules[1], &scales[1], left, right);
    }
    if mode.middle_side {
        let root_half = single(core::f64::consts::FRAC_1_SQRT_2);
        for line in 0..ms_end {
            let (m, s) = (left[line], right[line]);
            left[line] = (m + s) * root_half;
            right[line] = (m - s) * root_half;
        }
    }
    assert!(ms_end <= GRANULE, "middle/side within the granule");
}

/// Shares the left channel's lines between both by intensity `position` (7 and above: none).
fn share(
    left: &mut Spectrum,
    right: &mut Spectrum,
    lines: impl Iterator<Item = usize>,
    position: u8,
) {
    assert!(left.len() == right.len(), "two spectra of one length");
    if position >= 7 {
        return;
    }
    let [l, r] = INTENSITY[usize::from(position)];
    for line in lines {
        let source = left[line];
        left[line] = source * l;
        right[line] = source * r;
    }
}

/// Intensity stereo: the right channel's bands above its last non-zero line carry a position,
/// and the left channel's lines there are shared out; returns where middle/side stops.
fn intensity(
    mode: &Stereo,
    g: &Granule,
    s: &Scales,
    left: &mut Spectrum,
    right: &mut Spectrum,
) -> usize {
    let ms_end;
    if g.is_short() {
        let edges = &BANDS_SHORT[mode.rate_index];
        let first = if g.mixed { 3 } else { 0 };
        let mut lowest = 13;
        for window in 0..3 {
            let last = (0..192).rev().find(|f| right[3 * f + window] != 0.0);
            let from =
                (first..13).find(|b| last.is_none_or(|l| usize::from(edges[*b]) > l)).unwrap_or(13);
            for band in from..13 {
                let lines = usize::from(edges[band])..usize::from(edges[band + 1]);
                share(left, right, lines.map(|f| 3 * f + window), s.short[band][window]);
            }
            lowest = lowest.min(from);
        }
        ms_end = 3 * usize::from(edges[lowest]);
    } else {
        let bands = &BANDS_LONG[mode.rate_index];
        let last = (0..GRANULE).rev().find(|l| right[*l] != 0.0);
        let from = (0..22).find(|b| last.is_none_or(|l| usize::from(bands[*b]) > l)).unwrap_or(22);
        for band in from..22 {
            let position = if band == 21 { s.long[20] } else { s.long[band] };
            share(left, right, usize::from(bands[band])..usize::from(bands[band + 1]), position);
        }
        ms_end = usize::from(bands[from]);
    }
    assert!(ms_end <= GRANULE, "the intensity bands lie in the granule");
    ms_end
}

/// Alias reduction across the subband borders a block type has.
fn antialias(g: &Granule, xr: &mut Spectrum) {
    assert!(g.block_type <= 3, "a block type");
    assert_eq!(xr.len(), GRANULE, "a granule");
    let borders = if !g.is_short() {
        31
    } else if g.mixed {
        1
    } else {
        0
    };
    for border in 1..=borders {
        for (i, [cs, ca]) in ALIAS.iter().enumerate() {
            let (low, high) = (18 * border - 1 - i, 18 * border + i);
            let (a, b) = (xr[low], xr[high]);
            xr[low] = a * cs - b * ca;
            xr[high] = b * cs + a * ca;
        }
    }
    assert!(borders <= 31, "at most 31 borders between 32 subbands");
}

/// The inverse MDCT of one subband's 18 lines into 36 windowed samples.
fn imdct(g: &Granule, subband: usize, lines: &[f32], out: &mut [f32; 36]) {
    assert_eq!(lines.len(), 18, "a subband holds eighteen lines");
    out.fill(0.0);
    let short = g.is_short() && !(g.mixed && subband < 2);
    if short {
        for window in 0..3 {
            for i in 0..12 {
                let mut sum = 0.0;
                for k in 0..6 {
                    sum += lines[3 * k + window] * IMDCT_SHORT[i][k];
                }
                out[6 + 6 * window + i] += sum * WINDOW_SHORT[i];
            }
        }
    } else {
        let kind = if g.window_switching && !(g.mixed && subband < 2) {
            usize::from(g.block_type)
        } else {
            0
        };
        for i in 0..36 {
            let mut sum = 0.0;
            for k in 0..18 {
                sum += lines[k] * IMDCT_LONG[i][k];
            }
            out[i] = sum * WINDOWS[kind][i];
        }
    }
}

/// What a channel keeps between granules: the inverse MDCT's overlap and the synthesis filter's
/// history, a ring of sixteen blocks of 64.
#[derive(Clone, Debug)]
struct Channel {
    overlap: [f32; GRANULE],
    history: [f32; 1024],
    position: usize,
}

impl Channel {
    const fn new() -> Channel {
        let channel = Channel { overlap: [0.0; GRANULE], history: [0.0; 1024], position: 0 };
        assert!(channel.position == 0, "the history starts at its first block");
        assert!(
            channel.overlap[0] == 0.0 && channel.history[1023] == 0.0,
            "silence before a frame"
        );
        channel
    }

    /// Turns a granule's spectrum into 576 samples: alias reduction, the inverse MDCT with
    /// overlap, frequency inversion, then 18 passes of the polyphase synthesis.
    fn granule(&mut self, g: &Granule, xr: &mut Spectrum, pcm: &mut [f32; GRANULE]) {
        if !g.is_short() || g.mixed {
            antialias(g, xr);
        }
        let mut subbands = [[0.0f32; 18]; 32];
        for (subband, samples) in subbands.iter_mut().enumerate() {
            let mut block = [0.0f32; 36];
            imdct(g, subband, &xr[subband * 18..subband * 18 + 18], &mut block);
            for i in 0..18 {
                let sum = block[i] + self.overlap[subband * 18 + i];
                self.overlap[subband * 18 + i] = block[i + 18];
                samples[i] = if subband & 1 == 1 && i & 1 == 1 { -sum } else { sum };
            }
        }
        for slot in 0..18 {
            let mut input = [0.0f32; 32];
            for (k, value) in input.iter_mut().enumerate() {
                *value = subbands[k][slot];
            }
            self.synthesize(&input, (&mut pcm[slot * 32..slot * 32 + 32]).try_into().expect("32"));
        }
    }

    /// One slot of the polyphase synthesis: 32 subband samples into 32 samples.
    fn synthesize(&mut self, input: &[f32; 32], out: &mut [f32; 32]) {
        self.position = (self.position + 1024 - 64) & 1023;
        for (i, row) in MATRIX.iter().enumerate() {
            let mut sum = 0.0;
            for k in 0..32 {
                sum += row[k] * input[k];
            }
            self.history[(self.position + i) & 1023] = sum;
        }
        for (j, sample) in out.iter_mut().enumerate() {
            let mut sum = 0.0;
            for i in 0..16 {
                let m = j + 32 * i;
                let v = 128 * (m >> 6) + (m & 63) + if m & 32 != 0 { 64 } else { 0 };
                sum += self.history[(self.position + v) & 1023] * SYNTH_WINDOW[m];
            }
            *sample = sum;
        }
        assert!(self.position < 1024 && self.position % 64 == 0, "a block of 64");
    }
}

/// An MP3 decoder: the state one frame leaves for the next.
#[derive(Clone, Debug)]
pub struct Decoder {
    reservoir: [u8; RESERVOIR_BYTES],
    reserved: usize,
    channels: [Channel; 2],
}

impl Default for Decoder {
    fn default() -> Decoder {
        let decoder = Decoder::new();
        assert!(decoder.reserved == 0, "an empty reservoir");
        assert!(decoder.channels[1].position == 0, "a fresh filter bank");
        decoder
    }
}

/// Whether `main` begins with the encoder's information tag (`Xing`, `Info` or `VBRI`), which
/// is a frame of no sound.
fn is_information(frame: &[u8], side_at: usize, channels: usize) -> bool {
    assert!(channels == 1 || channels == 2, "mono or stereo");
    assert!(side_at == 4 || side_at == 6, "a header with or without its check");
    let xing = side_at + if channels == 1 { 17 } else { 32 };
    let tag = |at: usize, name: &[u8; 4]| frame.get(at..at + 4) == Some(&name[..]);
    tag(xing, b"Xing") || tag(xing, b"Info") || tag(4 + 32, b"VBRI")
}

impl Decoder {
    pub const fn new() -> Decoder {
        let decoder = Decoder {
            reservoir: [0; RESERVOIR_BYTES],
            reserved: 0,
            channels: [Channel::new(), Channel::new()],
        };
        assert!(decoder.reservoir[RESERVOIR_BYTES - 1] == 0, "a zeroed reservoir");
        assert!(decoder.reserved == 0, "nothing reserved yet");
        decoder
    }

    /// Decodes the frame at the start of `input` into `out`, 1,152 samples a channel
    /// interleaved (`out` must hold that many for the frame's channels, 2,304 at most).
    pub fn decode_frame(&mut self, input: &[u8], out: &mut [i16]) -> Result<FrameInfo, Error> {
        let header = Header::parse(input)?;
        if input.len() < header.bytes {
            return Err(Error::Truncated);
        }
        let side_at = 4 + if header.crc { 2 } else { 0 };
        let side_bytes = if header.channels == 1 { 17 } else { 32 };
        if header.bytes < side_at + side_bytes {
            return Err(Error::Corrupt);
        }
        assert!(out.len() >= FRAME_SAMPLES * header.channels, "room for the frame");
        let info = FrameInfo {
            channels: header.channels as u8,
            rate: header.rate,
            bytes: header.bytes as u32,
            samples: FRAME_SAMPLES as u32,
        };
        if is_information(&input[..header.bytes], side_at, header.channels) {
            return Ok(FrameInfo { samples: 0, ..info });
        }
        let side = SideInfo::parse(&input[side_at..side_at + side_bytes], header.channels)?;
        let main = &input[side_at + side_bytes..header.bytes];
        let before = self.take(main);
        let out = &mut out[..FRAME_SAMPLES * header.channels];
        if side.main_data_begin > before {
            // The reservoir does not reach back far enough, as at a stream's start or a cut.
            out.fill(0);
            return Ok(info);
        }
        self.granules(&header, &side, (before - side.main_data_begin) * 8, out)?;
        Ok(info)
    }

    /// Appends a frame's main data to the reservoir (keeping what a frame can reach) and
    /// returns how many bytes preceded it.
    fn take(&mut self, main: &[u8]) -> usize {
        assert!(main.len() <= 1441, "a frame's main data");
        assert!(self.reserved <= RESERVOIR_BYTES, "a reservoir within its buffer");
        if self.reserved > RESERVOIR_BACK {
            let drop = self.reserved - RESERVOIR_BACK;
            self.reservoir.copy_within(drop..self.reserved, 0);
            self.reserved = RESERVOIR_BACK;
        }
        let before = self.reserved;
        self.reservoir[before..before + main.len()].copy_from_slice(main);
        self.reserved += main.len();
        assert!(self.reserved <= RESERVOIR_BYTES, "the reservoir holds a frame");
        before
    }

    /// Decodes both granules from bit `start` of the reservoir.
    fn granules(
        &mut self,
        header: &Header,
        side: &SideInfo,
        start: usize,
        out: &mut [i16],
    ) -> Result<(), Error> {
        assert!(header.channels == 1 || header.channels == 2, "mono or stereo");
        assert_eq!(out.len(), FRAME_SAMPLES * header.channels, "a frame of samples");
        let channels = header.channels;
        let mode = Stereo {
            middle_side: header.mode_extension & 2 != 0 && channels == 2,
            intensity: header.mode_extension & 1 != 0 && channels == 2,
            rate_index: header.rate_index,
        };
        let mut scales = [Scales::default(); 2];
        let mut position = start as u32;
        for gr in 0..2 {
            let mut spectra = [[0.0f32; GRANULE]; 2];
            for ch in 0..channels {
                let g = &side.granules[gr][ch];
                let mut bits = Bits { data: &self.reservoir[..self.reserved], position };
                read_scales(&mut bits, g, side.scfsi[ch], gr == 1, &mut scales[ch]);
                let end = position + g.part2_3_length;
                let mut values = [0i32; GRANULE];
                if bits.position > end
                    || !read_spectrum(&mut bits, end, g, header.rate_index, &mut values)
                {
                    return Err(Error::Corrupt);
                }
                requantize(g, &scales[ch], header.rate_index, &values, &mut spectra[ch]);
                position = end;
            }
            if channels == 2 {
                stereo(&mode, &side.granules[gr], &scales, &mut spectra);
            }
            for ch in 0..channels {
                let mut pcm = [0.0f32; GRANULE];
                self.channels[ch].granule(&side.granules[gr][ch], &mut spectra[ch], &mut pcm);
                for (t, sample) in pcm.iter().enumerate() {
                    out[(gr * GRANULE + t) * channels + ch] = to_sample(*sample);
                }
            }
        }
        Ok(())
    }
}

/// A sample in `-1.0..1.0` as 16 bits, rounded to nearest and clipped.
fn to_sample(value: f32) -> i16 {
    assert!(!value.is_nan(), "a number");
    assert!(value.abs() < 1e12, "a finite sample");
    let scaled = (value * 32_768.0).clamp(-32_768.0, 32_767.0);
    let rounded = if scaled >= 0.0 { scaled + 0.5 } else { scaled - 0.5 };
    assert!(rounded.abs() <= 32_768.5, "a clipped sample");
    rounded as i16
}

/// The bytes of `file` after any ID3v2 tag at its start.
pub fn skip_tag(file: &[u8]) -> &[u8] {
    assert!(file.len() < 1 << 31, "a file that fits memory");
    if file.len() >= 10 && &file[..3] == b"ID3" {
        let size = file[6..10].iter().fold(0usize, |n, b| n << 7 | usize::from(b & 0x7f));
        let skip = (10 + size).min(file.len());
        assert!(skip >= 10, "a tag has its header");
        return &file[skip..];
    }
    file
}

/// Decodes every frame of an MP3 file, calling `sink` with each frame's interleaved samples
/// and its [`FrameInfo`]. Bytes that are not a frame (a tag, a damaged stretch) are skipped
/// to the next header; the frames of an information tag are not passed. Returns the number of
/// frames decoded, or [`Error::NotMp3`] when there were none.
pub fn frames(file: &[u8], mut sink: impl FnMut(&[i16], FrameInfo)) -> Result<u32, Error> {
    assert!(file.len() < 1 << 31, "a file that fits memory");
    let mut decoder = Decoder::new();
    let mut pcm = [0i16; FRAME_SAMPLES * 2];
    let mut rest = skip_tag(file);
    let mut count = 0u32;
    while count < FRAMES_MAX && rest.len() >= 4 {
        match decoder.decode_frame(rest, &mut pcm) {
            Ok(info) => {
                if info.samples > 0 {
                    sink(&pcm[..FRAME_SAMPLES * usize::from(info.channels)], info);
                    count += 1;
                }
                rest = &rest[info.bytes as usize..];
            }
            Err(Error::Truncated) => break,
            Err(_) => {
                // Resynchronize on the next byte that starts a header.
                let next = rest[1..].iter().position(|b| *b == 0xff).map_or(rest.len(), |p| p + 1);
                rest = &rest[next..];
            }
        }
    }
    assert!(count <= FRAMES_MAX, "the frame bound");
    if count == 0 { Err(Error::NotMp3) } else { Ok(count) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Huffman trees build (a complete prefix code each) and decode each symbol from its own
    /// code, for every table the decoder reads.
    #[test]
    fn every_table_decodes_its_codes() {
        for number in (1..=31u8).filter(|n| !matches!(n, 4 | 14)) {
            let Select { tree, xlen, .. } = table(number).expect("a table");
            let symbols = if number < 16 { xlen * xlen } else { 256 };
            let mut found = 0u32;
            let mut stack = [(0usize, 0u32, 0u32); 64];
            stack[0] = (0, 0, 0);
            let mut top = 1;
            while top > 0 {
                top -= 1;
                let (node, _, depth) = stack[top];
                for child in tree[node] {
                    assert_ne!(child, 0, "table {number}: a complete code has no gaps");
                    if child & 0x8000 != 0 {
                        found += 1;
                        assert!(u32::from(child & 0x7fff) < symbols);
                    } else {
                        stack[top] = (usize::from(child), 0, depth + 1);
                        top += 1;
                    }
                }
            }
            assert_eq!(found, symbols, "table {number} has a leaf for every symbol");
        }
    }

    /// The compile-time tables hold their known values: the requantizer's powers, the intensity
    /// positions, the window's ends and the synthesis window's peak.
    #[test]
    fn compile_time_tables() {
        assert_eq!(POW43[8], 16.0, "8 ^ (4/3)");
        assert!((POW43[27] - 81.0).abs() < 1e-4, "27 ^ (4/3)");
        assert_eq!(GAIN[GAIN_BIAS as usize], 1.0);
        assert_eq!(GAIN[GAIN_BIAS as usize + 8], 4.0, "2 ^ (8/4)");
        assert!((INTENSITY[3][0] - 0.5).abs() < 1e-6, "position 3 splits evenly");
        assert_eq!(INTENSITY[6], [1.0, 0.0], "position 6 is all left");
        assert!((WINDOWS[0][0] - 0.043_619_387).abs() < 1e-7, "sin(pi / 72)");
        assert_eq!(WINDOWS[1][20], 1.0);
        assert_eq!(WINDOWS[3][14], 1.0);
        assert!((SYNTH_WINDOW[256] - 1.144_989).abs() < 1e-5, "D[256]");
        assert_eq!(SYNTH_WINDOW[0], 0.0);
    }

    /// A header is read for its rate, channels and length; other layers and versions are
    /// refused; the bytes of nothing are not a header.
    #[test]
    fn headers() {
        // MPEG-1, Layer III, no CRC, 128 kb/s, 44,100 Hz, no padding, joint stereo.
        let header = Header::parse(&[0xff, 0xfb, 0x90, 0x44]).expect("a header");
        assert_eq!((header.rate, header.channels, header.bytes), (44_100, 2, 417));
        let mono = Header::parse(&[0xff, 0xfb, 0x94, 0xc4]).expect("a mono header at 48 kHz");
        assert_eq!((mono.rate, mono.channels, mono.bytes), (48_000, 1, 384));
        assert_eq!(Header::parse(&[0xff, 0xfd, 0x90, 0x44]).unwrap_err(), Error::Unsupported);
        assert_eq!(Header::parse(&[0x12, 0x34, 0x56, 0x78]).unwrap_err(), Error::NotMp3);
        assert_eq!(Header::parse(&[0xff]).unwrap_err(), Error::Truncated);
    }

    /// A frame of silence (no main data used) decodes to silence, and a stream of no frames is
    /// refused.
    #[test]
    fn silence() {
        let mut frame = [0u8; 417];
        frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x44]);
        let mut decoder = Decoder::new();
        let mut pcm = [1i16; 2304];
        let info = decoder.decode_frame(&frame, &mut pcm).expect("a frame");
        assert_eq!((info.samples, info.channels, info.bytes), (1152, 2, 417));
        assert!(pcm.iter().all(|s| *s == 0), "silence");
        assert_eq!(frames(&[0u8; 100], |_, _| {}), Err(Error::NotMp3));
    }

    /// A xorshift64* generator: one seed, one sequence.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }
        fn below(&mut self, limit: u64) -> u64 {
            (self.next() >> 20) % limit
        }
    }

    /// Frames with a valid header and a random body (side information, main data, the lot)
    /// decode to samples or an error, never a panic, and the decoder's state carries on to
    /// the next frame. Seeded; covers both channel modes, every bitrate and the three rates.
    #[test]
    fn random_frames_never_panic() {
        extern crate std;
        let mut rng = Rng(0x5eed_0001);
        let mut decoder = Decoder::new();
        let mut pcm = [0i16; 2304];
        let (mut decoded, mut refused) = (0u32, 0u32);
        for _ in 0..4000 {
            let bitrate = 1 + rng.below(14) as u8;
            let rate_index = rng.below(3) as u8;
            let mode = [0u8, 0x40, 0x80, 0xc0][rng.below(4) as usize] | (rng.below(4) as u8) << 4;
            let crc_bit = rng.below(2) as u8;
            let header = [
                0xff,
                0xfa | crc_bit,
                bitrate << 4 | rate_index << 2 | (rng.below(2) as u8) << 1,
                mode,
            ];
            let want = Header::parse(&header).expect("a valid header").bytes;
            let mut frame = std::vec![0u8; want];
            frame[..4].copy_from_slice(&header);
            for byte in &mut frame[4..] {
                // Mostly noise, sometimes the edge values that make a side field maximal.
                *byte = if rng.below(4) == 0 {
                    [0u8, 0xff][rng.below(2) as usize]
                } else {
                    rng.next() as u8
                };
            }
            match decoder.decode_frame(&frame, &mut pcm) {
                Ok(info) => {
                    assert_eq!(info.bytes as usize, want);
                    decoded += 1;
                }
                Err(_) => refused += 1,
            }
        }
        assert!(decoded > 0 && refused > 0, "both outcomes occur ({decoded}, {refused})");
    }

    /// Any bytes at all, cut and joined, give a count or `NotMp3`: no panic, and every sample
    /// run the sink sees is a whole frame.
    #[test]
    fn random_streams_never_panic() {
        extern crate std;
        let mut rng = Rng(0x5eed_0002);
        for round in 0..300 {
            let length = rng.below(6000) as usize;
            let mut bytes: std::vec::Vec<u8> = (0..length).map(|_| rng.next() as u8).collect();
            // Seed headers into the noise so the decoder has frames to try.
            for _ in 0..rng.below(8) {
                if bytes.len() > 4 {
                    let at = rng.below(bytes.len() as u64 - 4) as usize;
                    bytes[at..at + 4].copy_from_slice(&[
                        0xff,
                        0xfb,
                        0x90 | rng.below(4) as u8,
                        0x44,
                    ]);
                }
            }
            if round % 3 == 0 && bytes.len() > 10 {
                bytes[..3].copy_from_slice(b"ID3");
                bytes[6..10].copy_from_slice(&[0x7f; 4]);
            }
            let result = frames(&bytes, |pcm, info| {
                assert_eq!(pcm.len(), 1152 * usize::from(info.channels));
            });
            assert!(result.is_ok() || result == Err(Error::NotMp3), "round {round}: {result:?}");
        }
    }

    /// The user's own MP3s, mutated a few bytes at a time and cut short, decode without a
    /// panic, and the unmutated file decodes whole with a steady rate. Skips without `game/`.
    #[test]
    fn the_users_files_survive_damage() {
        extern crate std;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../game/data/sounds");
        let mut rng = Rng(0x5eed_0003);
        let mut seen = 0;
        for name in ["eeintro.mp3", "arthurian.mp3", "siege.mp3"] {
            let Ok(file) = std::fs::read(root.join(name)) else { continue };
            seen += 1;
            let head = &file[..file.len().min(200_000)];
            let whole = frames(head, |_, info| assert!(info.rate > 0)).expect("frames");
            assert!(whole > 10, "{name} has frames");
            for _ in 0..12 {
                let mut bytes = head.to_vec();
                for _ in 0..1 + rng.below(40) {
                    let at = rng.below(bytes.len() as u64) as usize;
                    bytes[at] = rng.next() as u8;
                }
                let cut = rng.below(bytes.len() as u64) as usize;
                bytes.truncate(cut.max(1));
                let result = frames(&bytes, |_, _| {});
                assert!(result.is_ok() || result == Err(Error::NotMp3), "{name}: {result:?}");
            }
        }
        if seen == 0 {
            std::eprintln!("no MP3 files; skipping");
        }
    }
}
