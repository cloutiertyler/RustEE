//! A baseline JPEG writer, for the game's pictures under "Take JPG Screenshots"
//! (`GESurface::Save` with its format 2, whose library and settings are not traced): every
//! component at full size, the standard's example quantization at quality 75 and its luminance
//! Huffman tables for all three **[port]**. The bytes go to the caller one at a time, so nothing
//! is allocated and no size has to be guessed.

use crate::jpeg::NATURAL;

/// `cos(k · π / 16)`, for `k` from 0 to 8; the rest of the circle follows by symmetry.
const COSINES: [f32; 9] = [
    1.0,
    0.980_785_25,
    0.923_879_5,
    0.831_469_6,
    0.707_106_77,
    0.555_570_24,
    0.382_683_43,
    0.195_090_32,
    0.0,
];

/// The standard's quantization examples (tables K.1 and K.2) in rows, brightness then colour.
const QUANTIZATION: [[u8; 64]; 2] = [
    [
        16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69,
        56, 14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81,
        104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
    ],
    [
        17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99,
        99, 47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
        99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    ],
];

/// The first coefficients' code lengths and sizes (table K.3).
const FIRST_COUNTS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const FIRST_VALUES: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
/// The others' code lengths and runs with sizes (table K.5).
const REST_COUNTS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d];
const REST_VALUES: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07,
    0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0,
    0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28,
    0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
    0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7,
    0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5,
    0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2,
    0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

/// The longest side a JPEG's header holds.
const SIDE_MAX: u32 = 65_535;
/// No run longer than this fits one code.
const RUN_MAX: u32 = 15;

/// A value's code and its length in bits; 0 for a value the table lacks.
type Codes = [(u16, u8); 256];

/// The codes of a table given as counts by length and values: each length's codes follow the
/// last length's, doubled (the standard's annex C).
fn codes(counts: &[u8; 16], values: &[u8]) -> Codes {
    let mut made = [(0u16, 0u8); 256];
    let (mut code, mut next) = (0u32, 0usize);
    for (length, count) in (1u8..=16).zip(counts) {
        for value in &values[next..next + usize::from(*count)] {
            made[usize::from(*value)] = (u16::try_from(code).expect("16 bits at most"), length);
            code += 1;
        }
        next += usize::from(*count);
        code <<= 1;
    }
    assert_eq!(next, values.len(), "a length for every value");
    assert!(code <= 1 << 17, "codes that fit their lengths");
    made
}

/// The entropy-coded bits on their way to the caller: a byte of ones is followed by a zero.
struct Bits<'s> {
    sink: &'s mut dyn FnMut(u8),
    held: u32,
    count: u32,
}

impl Bits<'_> {
    /// Sends the low `length` bits of `value`.
    fn put(&mut self, value: u32, length: u32) {
        assert!(length <= 16, "a code or a coefficient's bits");
        assert!(value >> length == 0, "no more bits than said");
        self.held = self.held << length | value;
        self.count += length;
        while self.count >= 8 {
            self.count -= 8;
            let byte = (self.held >> self.count & 0xff) as u8;
            (self.sink)(byte);
            if byte == 0xff {
                (self.sink)(0);
            }
        }
        self.held &= (1 << self.count) - 1;
    }

    /// Sends a coefficient's bits after its code: itself when positive, else one less than it
    /// in as many bits.
    fn put_value(&mut self, (code, length): (u16, u8), value: i32, size: u32) {
        assert!(length > 0, "a value the table has");
        assert!(size <= 11, "a baseline coefficient");
        self.put(u32::from(code), u32::from(length));
        let bits = if value < 0 { value - 1 } else { value };
        self.put(u32::from_ne_bytes(bits.to_ne_bytes()) & ((1 << size) - 1), size);
    }
}

/// The quantization of `table` at quality 75: half the standard's.
fn quantizer(table: &[u8; 64]) -> [u8; 64] {
    let made = table.map(|q| u8::midpoint(q, 1).max(1));
    assert!(made.iter().all(|q| *q >= 1), "no division by zero");
    assert!(made.iter().zip(table).all(|(m, q)| m <= q), "finer than the example");
    made
}

/// `cos((2x + 1) · u · π / 16)`.
fn cosine(x: u32, u: u32) -> f32 {
    let turn = (2 * x + 1) * u % 32;
    let half = if turn > 16 { 32 - turn } else { turn };
    let value = if half > 8 { -COSINES[16 - half as usize] } else { COSINES[half as usize] };
    assert!(x < 8 && u < 8, "within a block");
    assert!(value.abs() <= 1.0, "a cosine");
    value
}

/// The factors of the 8 frequencies at the 8 places, `cosine` with the transform's scales.
fn factors() -> [[f32; 8]; 8] {
    let mut made = [[0.0; 8]; 8];
    for (u, row) in (0u32..).zip(&mut made) {
        let scale = if u == 0 { 0.5 * COSINES[4] } else { 0.5 };
        for (x, factor) in (0u32..).zip(row) {
            *factor = scale * cosine(x, u);
        }
    }
    assert!((made[0][0] - 0.353_553_4).abs() < 1.0e-6, "the mean's factor");
    assert!(made.iter().flatten().all(|f| f.abs() <= 0.5), "at most a half");
    made
}

/// `block`'s coefficients (rows of frequencies), quantized by `quantizer`.
fn transform(block: &[f32; 64], factors: &[[f32; 8]; 8], quantizer: &[u8; 64]) -> [i32; 64] {
    let mut rows = [0.0f32; 64];
    for y in 0..8 {
        for u in 0..8 {
            rows[y * 8 + u] = (0..8).map(|x| block[y * 8 + x] * factors[u][x]).sum();
        }
    }
    let mut made = [0i32; 64];
    for v in 0..8 {
        for u in 0..8 {
            let sum: f32 = (0..8).map(|y| rows[y * 8 + u] * factors[v][y]).sum();
            let share = sum / f32::from(quantizer[v * 8 + u]);
            #[allow(clippy::cast_possible_truncation, reason = "samples of 8 bits")]
            let rounded = (if share < 0.0 { share - 0.5 } else { share + 0.5 }) as i32;
            made[v * 8 + u] = rounded.clamp(-1023, 1023);
        }
    }
    assert!(block.iter().all(|s| s.abs() <= 128.5), "samples about zero");
    made
}

/// How many bits `value`'s magnitude takes.
fn size_of(value: i32) -> u32 {
    let size = 32 - value.unsigned_abs().leading_zeros();
    assert!(size <= 11, "a baseline coefficient");
    assert!(value == 0 || size > 0, "a size for a value");
    size
}

/// Sends one block: its first coefficient as the change from `before`, the rest as runs of
/// zeros. Returns the first.
fn put_block(
    bits: &mut Bits<'_>,
    block: &[i32; 64],
    before: i32,
    (first, rest): (&Codes, &Codes),
) -> i32 {
    let change = block[0] - before;
    let size = size_of(change);
    bits.put_value(first[size as usize], change, size);
    let mut run = 0u32;
    for place in &NATURAL[1..] {
        let value = block[usize::from(*place)];
        if value == 0 {
            run += 1;
            continue;
        }
        while run > RUN_MAX {
            let (code, length) = rest[0xf0];
            bits.put(u32::from(code), u32::from(length));
            run -= RUN_MAX + 1;
        }
        let size = size_of(value);
        bits.put_value(rest[(run << 4 | size) as usize], value, size);
        run = 0;
    }
    if run > 0 {
        let (code, length) = rest[0];
        bits.put(u32::from(code), u32::from(length));
    }
    assert!(run < 64, "within the block");
    assert!(bits.count < 8, "whole bytes sent");
    block[0]
}

/// A pixel's brightness and two colour differences, each about zero.
fn components([r, g, b]: [u8; 3]) -> [f32; 3] {
    let (r, g, b) = (f32::from(r), f32::from(g), f32::from(b));
    let made = [
        0.299 * r + 0.587 * g + 0.114 * b - 128.0,
        -0.168_736 * r - 0.331_264 * g + 0.5 * b,
        0.5 * r - 0.418_688 * g - 0.081_312 * b,
    ];
    assert!(made.iter().all(|c| c.abs() <= 128.5), "eight bits about zero");
    made
}

/// Sends everything before the pixels: the tables, the size and the scan's components.
fn put_headers((width, height): (u16, u16), tables: &[[u8; 64]; 2], sink: &mut dyn FnMut(u8)) {
    let mut send = |bytes: &[u8]| bytes.iter().for_each(|b| sink(*b));
    send(&[0xff, 0xd8, 0xff, 0xe0, 0, 16]);
    send(b"JFIF\0");
    send(&[1, 1, 0, 0, 1, 0, 1, 0, 0]);
    for (number, table) in (0u8..).zip(tables) {
        send(&[0xff, 0xdb, 0, 67, number]);
        NATURAL.iter().for_each(|place| send(&[table[usize::from(*place)]]));
    }
    let ([h1, h0], [w1, w0]) = (height.to_be_bytes(), width.to_be_bytes());
    send(&[0xff, 0xc0, 0, 17, 8, h1, h0, w1, w0, 3]);
    send(&[1, 0x11, 0, 2, 0x11, 1, 3, 0x11, 1]);
    send(&[0xff, 0xc4, 0, 19 + 12, 0x00]);
    send(&FIRST_COUNTS);
    send(&FIRST_VALUES);
    send(&[0xff, 0xc4, 0, 19 + 162, 0x10]);
    send(&REST_COUNTS);
    send(&REST_VALUES);
    send(&[0xff, 0xda, 0, 12, 3, 1, 0, 2, 0, 3, 0, 0, 63, 0]);
    assert!(width > 0 && height > 0, "a picture with pixels");
    assert!(tables.iter().flatten().all(|q| *q > 0), "quantizers that divide");
}

/// Writes `pixels` (red, green and blue, rows from the top) as a JPEG of `width` by `height`,
/// a byte at a time into `sink`. A block past the right or bottom edge repeats the edge's
/// pixels. Returns the bytes written.
pub fn write((width, height): (u32, u32), pixels: &[[u8; 3]], sink: &mut dyn FnMut(u8)) -> u64 {
    assert!((1..=SIDE_MAX).contains(&width) && (1..=SIDE_MAX).contains(&height), "a JPEG's size");
    assert_eq!(pixels.len() as u64, u64::from(width) * u64::from(height), "a whole picture");
    let mut written = 0u64;
    let mut counted = |byte: u8| {
        written += 1;
        sink(byte);
    };
    let tables = [quantizer(&QUANTIZATION[0]), quantizer(&QUANTIZATION[1])];
    let size = (u16::try_from(width), u16::try_from(height));
    let (Ok(across), Ok(down)) = size else { unreachable!("sides within 16 bits") };
    put_headers((across, down), &tables, &mut counted);
    let table = (&codes(&FIRST_COUNTS, &FIRST_VALUES), &codes(&REST_COUNTS, &REST_VALUES));
    let (factors, mut before) = (factors(), [0i32; 3]);
    let mut bits = Bits { sink: &mut counted, held: 0, count: 0 };
    for top in (0..height).step_by(8) {
        for left in (0..width).step_by(8) {
            let mut blocks = [[0.0f32; 64]; 3];
            for place in 0..64u32 {
                let (x, y) = (left + place % 8, top + place / 8);
                let (x, y) = (x.min(width - 1) as usize, y.min(height - 1) as usize);
                let sample = components(pixels[y * width as usize + x]);
                for (block, value) in blocks.iter_mut().zip(sample) {
                    block[place as usize] = value;
                }
            }
            for (n, block) in blocks.iter().enumerate() {
                let made = transform(block, &factors, &tables[n.min(1)]);
                before[n] = put_block(&mut bits, &made, before[n], table);
            }
        }
    }
    // The last byte is filled with ones.
    let left = (8 - bits.count) % 8;
    bits.put((1 << left) - 1, left);
    counted(0xff);
    counted(0xd9);
    written
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::vec;
    use std::vec::Vec;

    /// A picture written is read back by the game's own decoder at its size, each pixel near
    /// what it was: a smooth ramp in three colours whose sides are not whole blocks.
    #[test]
    fn a_picture_reads_back() {
        let (width, height) = (37u32, 21u32);
        #[allow(clippy::cast_possible_truncation, reason = "a small picture's colours")]
        let pixel = |x: u32, y: u32| [(x * 6) as u8, (y * 12) as u8, (255 - x * 3 - y * 3) as u8];
        let pixels: Vec<[u8; 3]> =
            (0..height).flat_map(|y| (0..width).map(move |x| pixel(x, y))).collect();
        let mut file = Vec::new();
        let written = super::write((width, height), &pixels, &mut |b| file.push(b));
        assert_eq!(written, file.len() as u64);
        assert_eq!((&file[..2], &file[file.len() - 2..]), (&[0xff, 0xd8][..], &[0xff, 0xd9][..]));
        let frame = crate::jpeg::frame(&file).expect("a JPEG");
        assert_eq!((frame.width, frame.height, frame.components), (width, height, 3));
        let mut coefficients = vec![0i16; crate::jpeg::coefficient_count(&frame) as usize];
        let mut read = vec![0u32; pixels.len()];
        crate::jpeg::decode(&file, &mut coefficients, &mut read).expect("a picture");
        for (was, is) in pixels.iter().zip(&read) {
            let [_, r, g, b] = is.to_be_bytes();
            let off = |a: u8, b: u8| a.abs_diff(b);
            assert!(off(was[0], r) < 24 && off(was[1], g) < 24 && off(was[2], b) < 24, "{was:?}");
        }
    }

    /// One pixel is a picture too, and a flat one is a few bytes a block.
    #[test]
    fn small_and_flat_pictures() {
        let mut file = Vec::new();
        super::write((1, 1), &[[200, 100, 50]], &mut |b| file.push(b));
        assert_eq!(crate::jpeg::frame(&file).map(|f| (f.width, f.height)), Ok((1, 1)));
        let mut flat = 0u64;
        super::write((64, 64), &[[90; 3]; 4096], &mut |_| flat += 1);
        assert!(flat < file.len() as u64 + 64 * 3, "{flat} bytes");
    }
}
