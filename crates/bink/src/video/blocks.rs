//! The eight-by-eight blocks of a plane. A block's type comes from the block types bundle:
//!
//! | Type | Block |
//! | --- | --- |
//! | 0 | skip: the previous picture's block, unchanged |
//! | 1 | scaled: a block of types 3, 5, 6, 8 or 9 (from the sub-block types bundle) drawn at double size over 16 by 16 |
//! | 2 | motion: the previous picture's block at an offset |
//! | 3 | run: a pattern's order of the 64 pixels filled in runs, each one colour or a colour each |
//! | 4 | residue: a motion block plus a residue coded bit plane by bit plane |
//! | 5 | intra: a DCT block from a DC value and coded coefficients |
//! | 6 | fill: one colour |
//! | 7 | inter: a motion block plus a DCT block |
//! | 8 | pattern: two colours and a bit per pixel |
//! | 9 | raw: 64 colours |
//!
//! A scaled block takes one block type value for its two columns, on both of its rows; the
//! second row skips over it. The DCT and residue coefficients are coded in a list of groups
//! refined pass by pass, most significant bit first (`coefficients`, `residue`).

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "pixels are clamped to bytes, and offsets fit the planes"
)]

use super::{Bundles, Source};
use crate::Error;
use crate::bits::Bits;
use crate::tables::{INTER_QUANT, INTRA_QUANT, PATTERNS, SCAN};

/// The plane being decoded, and the same plane of the previous picture.
#[derive(Debug)]
pub struct Plane<'p> {
    pub pixels: &'p mut [u8],
    pub reference: &'p [u8],
    pub stride: u32,
    pub rows: u32,
}

/// The block types.
const SKIP: u8 = 0;
const SCALED: u8 = 1;
const MOTION: u8 = 2;
const RUN: u8 = 3;
const RESIDUE: u8 = 4;
const INTRA: u8 = 5;
const FILL: u8 = 6;
const INTER: u8 = 7;
const PATTERN: u8 = 8;
const RAW: u8 = 9;

/// An eight-by-eight block being built before it is drawn.
type Block = [u8; 64];

/// Decodes the blocks of block row `row`, `columns` blocks wide.
pub(super) fn decode_row(
    bundles: &mut Bundles,
    bits: &mut Bits,
    plane: &mut Plane,
    row: u32,
    columns: u32,
) -> Result<(), Error> {
    assert!(plane.stride >= columns * 8, "the plane holds the row");
    assert!(plane.rows >= (row + 1) * 8);
    let mut column = 0;
    while column < columns {
        let at = (row * 8 * plane.stride + column * 8) as usize;
        let kind = bundles.take(Source::BlockTypes)?;
        if kind == SCALED {
            if row & 1 == 0 {
                scaled(bundles, bits, plane, at)?;
            }
            column += 2;
            continue;
        }
        match kind {
            SKIP => copy(plane, at, at),
            MOTION => {
                let from = motion(bundles, plane, row, column)?;
                copy(plane, from, at);
            }
            RESIDUE => {
                let from = motion(bundles, plane, row, column)?;
                copy(plane, from, at);
                let mask_count = bits.read(7);
                let mut residue = [0i32; 64];
                residue_coefficients(bits, &mut residue, mask_count);
                add(plane, at, &residue);
            }
            INTER => {
                let from = motion(bundles, plane, row, column)?;
                copy(plane, from, at);
                let mut coefficients = [0i32; 64];
                coefficients[0] = bundles.take_dc(Source::InterDc)?;
                dct_coefficients(bits, &mut coefficients, &INTER_QUANT);
                idct(&mut coefficients);
                add(plane, at, &coefficients);
            }
            RUN | INTRA | FILL | PATTERN | RAW => {
                let mut block = [0u8; 64];
                small(bundles, bits, kind, &mut block)?;
                put(plane, at, &block);
            }
            _ => return Err(Error::Corrupt),
        }
        column += 1;
    }
    Ok(())
}

/// Draws a scaled block: an eight-by-eight block of a sub-block type, each pixel doubled.
fn scaled(
    bundles: &mut Bundles,
    bits: &mut Bits,
    plane: &mut Plane,
    at: usize,
) -> Result<(), Error> {
    assert!(plane.stride % 16 == 0, "chroma rows are half a multiple of 32");
    let kind = bundles.take(Source::SubBlockTypes)?;
    if !matches!(kind, RUN | INTRA | FILL | PATTERN | RAW) {
        return Err(Error::Corrupt);
    }
    let mut block = [0u8; 64];
    small(bundles, bits, kind, &mut block)?;
    let stride = plane.stride as usize;
    if at % stride + 16 > stride || at + 15 * stride + 16 > plane.pixels.len() {
        return Err(Error::Corrupt);
    }
    for y in 0..16 {
        for x in 0..16 {
            plane.pixels[at + y * stride + x] = block[(y / 2) * 8 + x / 2];
        }
    }
    assert!(plane.pixels[at + 15 * stride + 15] == block[63], "the last pixel doubled");
    Ok(())
}

/// Builds a block that needs no reference: run, intra, fill, pattern or raw.
fn small(bundles: &mut Bundles, bits: &mut Bits, kind: u8, block: &mut Block) -> Result<(), Error> {
    assert!(matches!(kind, RUN | INTRA | FILL | PATTERN | RAW), "a block without a reference");
    assert!(!bits.overrun() || bits.left() == 0);
    match kind {
        RUN => {
            let order = &PATTERNS[bits.read(4) as usize];
            let mut filled = 0usize;
            while filled < 63 {
                let run = usize::from(bundles.take(Source::Run)?) + 1;
                if filled + run > 64 {
                    return Err(Error::Corrupt);
                }
                if bits.flag() {
                    let color = bundles.take(Source::Colors)?;
                    for pixel in &order[filled..filled + run] {
                        block[usize::from(*pixel)] = color;
                    }
                } else {
                    for pixel in &order[filled..filled + run] {
                        block[usize::from(*pixel)] = bundles.take(Source::Colors)?;
                    }
                }
                filled += run;
            }
            if filled == 63 {
                block[usize::from(order[63])] = bundles.take(Source::Colors)?;
            }
        }
        INTRA => {
            let mut coefficients = [0i32; 64];
            coefficients[0] = bundles.take_dc(Source::IntraDc)?;
            dct_coefficients(bits, &mut coefficients, &INTRA_QUANT);
            idct(&mut coefficients);
            for (pixel, value) in block.iter_mut().zip(coefficients) {
                *pixel = value.clamp(0, 255) as u8;
            }
        }
        FILL => block.fill(bundles.take(Source::Colors)?),
        PATTERN => {
            let colors = [bundles.take(Source::Colors)?, bundles.take(Source::Colors)?];
            for y in 0..8 {
                let bits = bundles.take(Source::Pattern)?;
                for x in 0..8 {
                    block[y * 8 + x] = colors[usize::from(bits >> x & 1)];
                }
            }
        }
        RAW => {
            for pixel in block.iter_mut() {
                *pixel = bundles.take(Source::Colors)?;
            }
        }
        _ => unreachable!("the caller checked the kind"),
    }
    Ok(())
}

/// The reference block's offset for a motion block at `row`, `column`: refused unless the
/// whole block lies in the plane.
fn motion(bundles: &mut Bundles, plane: &Plane, row: u32, column: u32) -> Result<usize, Error> {
    assert!(column * 8 < plane.stride && row * 8 < plane.rows, "the block is in the plane");
    let x = (column * 8) as i32 + i32::from(bundles.take(Source::XOffset)? as i8);
    let y = (row * 8) as i32 + i32::from(bundles.take(Source::YOffset)? as i8);
    if x < 0 || y < 0 || x + 8 > plane.stride as i32 || y + 8 > plane.rows as i32 {
        return Err(Error::Corrupt);
    }
    let from = (y as u32 * plane.stride + x as u32) as usize;
    assert!(from + 7 * plane.stride as usize + 8 <= plane.reference.len());
    Ok(from)
}

/// Copies the reference picture's block at `from` to the current picture's at `at`.
fn copy(plane: &mut Plane, from: usize, at: usize) {
    let stride = plane.stride as usize;
    assert!(from + 7 * stride + 8 <= plane.reference.len());
    assert!(at + 7 * stride + 8 <= plane.pixels.len());
    for y in 0..8 {
        let source = &plane.reference[from + y * stride..][..8];
        plane.pixels[at + y * stride..][..8].copy_from_slice(source);
    }
}

/// Writes a built block.
fn put(plane: &mut Plane, at: usize, block: &Block) {
    let stride = plane.stride as usize;
    assert!(at % stride + 8 <= stride, "the block is inside its row");
    assert!(at + 7 * stride + 8 <= plane.pixels.len());
    for y in 0..8 {
        plane.pixels[at + y * stride..][..8].copy_from_slice(&block[y * 8..][..8]);
    }
}

/// Adds a block of differences to the block at `at`, each pixel wrapping at 256 as a byte
/// addition does (the oracle's output shows the wrap where a sum leaves the byte).
fn add(plane: &mut Plane, at: usize, differences: &[i32; 64]) {
    let stride = plane.stride as usize;
    assert!(at % stride + 8 <= stride, "the block is inside its row");
    assert!(at + 7 * stride + 8 <= plane.pixels.len());
    for y in 0..8 {
        for x in 0..8 {
            let pixel = &mut plane.pixels[at + y * stride + x];
            *pixel = (i32::from(*pixel) + differences[y * 8 + x]) as u8;
        }
    }
}

/// The coefficient list both codings walk: entries of a scan position and a mode. Mode 0 is a
/// group of 4 not yet split from its following 12, mode 1 a group of 16 (its first 4 already
/// split off), mode 2 a group of 4, mode 3 a single coefficient not yet significant; position
/// and mode both 0 is a spent entry. New groups go on the end, new singles on the front.
struct List {
    positions: [u8; 128],
    modes: [u8; 128],
    start: usize,
    end: usize,
}

impl List {
    fn new(entries: &[(u8, u8)]) -> List {
        assert!(!entries.is_empty() && entries.len() <= 8, "a few starting entries");
        let mut list = List { positions: [0; 128], modes: [0; 128], start: 64, end: 64 };
        for (position, mode) in entries {
            list.positions[list.end] = *position;
            list.modes[list.end] = *mode;
            list.end += 1;
        }
        assert!(list.end == 64 + entries.len());
        list
    }

    fn append(&mut self, position: u8, mode: u8) {
        assert!(self.end < 128, "at most 64 entries follow the start");
        self.positions[self.end] = position;
        self.modes[self.end] = mode;
        self.end += 1;
        assert!(position < 64, "a scan position");
    }

    fn prepend(&mut self, position: u8) {
        assert!(self.start > 0, "at most 64 singles precede the start");
        self.start -= 1;
        self.positions[self.start] = position;
        self.modes[self.start] = 3;
        assert!(position < 64, "a scan position");
    }
}

/// A coefficient's value at bit plane `bits`: a sign alone at plane 0, else the plane's bit
/// set above `bits` read bits, then a sign.
fn coefficient(bits: &mut Bits, plane: u32) -> i32 {
    assert!(plane < 15, "four bits less one");
    let value = if plane == 0 { 1 } else { (bits.read(plane) | 1 << plane) as i32 };
    assert!(value > 0 && value < 1 << 16);
    if bits.flag() { -value } else { value }
}

/// Reads an intra or inter block's AC coefficients and quantizer and dequantizes the block
/// (its DC value already in place) by the table, in 1/2048ths. The library's tables are in
/// pixel order, not scan order.
fn dct_coefficients(bits: &mut Bits, block: &mut [i32; 64], quant: &[[u32; 64]; 16]) {
    let mut list = List::new(&[(4, 0), (24, 0), (44, 0), (1, 3), (2, 3), (3, 3)]);
    // The scan positions that received a value, for the dequantizer.
    let mut coded = [0u8; 64];
    let mut coded_count = 0;
    let top = bits.read(4);
    assert!(top < 16);
    for plane in (0..top).rev() {
        let mut at = list.start;
        while at < list.end {
            let (position, mode) = (list.positions[at], list.modes[at]);
            if (position == 0 && mode == 0) || !bits.flag() {
                at += 1;
                continue;
            }
            match mode {
                0 | 2 => {
                    if mode == 0 {
                        list.positions[at] = position + 4;
                        list.modes[at] = 1;
                    } else {
                        list.positions[at] = 0;
                        list.modes[at] = 0;
                        at += 1;
                    }
                    for first in position..position + 4 {
                        if bits.flag() {
                            list.prepend(first);
                        } else {
                            block[usize::from(SCAN[usize::from(first)])] = coefficient(bits, plane);
                            coded[coded_count] = first;
                            coded_count += 1;
                        }
                    }
                }
                1 => {
                    list.modes[at] = 2;
                    for group in 1..4 {
                        list.append(position + 4 * group, 2);
                    }
                }
                _ => {
                    block[usize::from(SCAN[usize::from(position)])] = coefficient(bits, plane);
                    coded[coded_count] = position;
                    coded_count += 1;
                    list.positions[at] = 0;
                    list.modes[at] = 0;
                    at += 1;
                }
            }
        }
    }
    assert!(coded_count <= 63, "each AC coefficient is coded once");
    assert!(list.start <= list.end && list.end <= 128);
    let table = &quant[bits.read(4) as usize];
    // The product wraps at 32 bits and shifts as a signed value, as the library computes it.
    let dequantize = |value: i32, factor: u32| (value.wrapping_mul(factor as i32)) >> 11;
    block[0] = dequantize(block[0], table[0]);
    for position in &coded[..coded_count] {
        let pixel = usize::from(SCAN[usize::from(*position)]);
        block[pixel] = dequantize(block[pixel], table[pixel]);
    }
}

/// Reads a residue block: bit planes from `1 << n` (n in three bits) down to 1, each first
/// refining the coefficients already significant, then walking the list for new ones, until
/// `mask_count` bits of magnitude have been placed.
fn residue_coefficients(bits: &mut Bits, block: &mut [i32; 64], mask_count: u32) {
    let mut list = List::new(&[(4, 0), (24, 0), (44, 0), (0, 2)]);
    let mut significant = [0u8; 64];
    let mut significant_count = 0;
    let mut left = mask_count as i32;
    let mut mask = 1i32 << bits.read(3);
    assert!(mask <= 128 && mask_count < 128, "three and seven bits");
    while mask != 0 {
        for pixel in &significant[..significant_count] {
            if !bits.flag() {
                continue;
            }
            let value = &mut block[usize::from(*pixel)];
            *value += if *value < 0 { -mask } else { mask };
            left -= 1;
            if left < 0 {
                return;
            }
        }
        let mut at = list.start;
        while at < list.end {
            let (position, mode) = (list.positions[at], list.modes[at]);
            if (position == 0 && mode == 0) || !bits.flag() {
                at += 1;
                continue;
            }
            match mode {
                0 | 2 => {
                    if mode == 0 {
                        list.positions[at] = position + 4;
                        list.modes[at] = 1;
                    } else {
                        list.positions[at] = 0;
                        list.modes[at] = 0;
                        at += 1;
                    }
                    for first in position..position + 4 {
                        if bits.flag() {
                            list.prepend(first);
                        } else {
                            let pixel = SCAN[usize::from(first)];
                            significant[significant_count] = pixel;
                            significant_count += 1;
                            block[usize::from(pixel)] = if bits.flag() { -mask } else { mask };
                            left -= 1;
                            if left < 0 {
                                return;
                            }
                        }
                    }
                }
                1 => {
                    list.modes[at] = 2;
                    for group in 1..4 {
                        list.append(position + 4 * group, 2);
                    }
                }
                _ => {
                    let pixel = SCAN[usize::from(position)];
                    significant[significant_count] = pixel;
                    significant_count += 1;
                    block[usize::from(pixel)] = if bits.flag() { -mask } else { mask };
                    list.positions[at] = 0;
                    list.modes[at] = 0;
                    at += 1;
                    left -= 1;
                    if left < 0 {
                        return;
                    }
                }
            }
        }
        assert!(significant_count <= 64, "each pixel turns significant once");
        mask >>= 1;
    }
}

/// The library's fixed-point constants: cos(pi/4), and the rotation's factors, in 1/2048ths
/// after the shift (the code multiplies by them and shifts right 11).
const C4: i64 = 2896;
const C6: i64 = 2217;
const C2: i64 = 3784;
const C26: i64 = -5352;

/// One eight-point inverse transform of `input[k * step]` into `output[k * step]`.
fn transform(input: [i64; 8], output: &mut [i64; 8]) {
    let [s0, s1, s2, s3, s4, s5, s6, s7] = input;
    assert!(input.iter().all(|v| v.unsigned_abs() < 1 << 40), "wide enough not to overflow");
    let even_sum = s0 + s4;
    let even_difference = s0 - s4;
    let pair_sum = s2 + s6;
    let pair_rotated = (C4 * (s2 - s6)) >> 11;
    let odd_a = s5 + s3;
    let odd_b = s5 - s3;
    let odd_c = s1 + s7;
    let odd_d = s1 - s7;
    let b0 = odd_a + odd_c;
    let b1 = (C2 * (odd_b + odd_d)) >> 11;
    let b2 = ((C26 * odd_b) >> 11) - b0 + b1;
    let b3 = ((C4 * (odd_c - odd_a)) >> 11) - b2;
    let b4 = ((C6 * odd_d) >> 11) + b3 - b1;
    *output = [
        even_sum + pair_sum + b0,
        even_difference + pair_rotated - pair_sum + b2,
        even_difference - pair_rotated + pair_sum + b3,
        even_sum - pair_sum - b4,
        even_sum - pair_sum + b4,
        even_difference - pair_rotated + pair_sum - b3,
        even_difference + pair_rotated - pair_sum - b2,
        even_sum + pair_sum - b0,
    ];
    assert!(output[0] + output[7] == 2 * (even_sum + pair_sum), "the outer pair's mean");
}

/// The inverse DCT in place: columns, then rows, each row's outputs rounded and divided by
/// 256. Wide arithmetic so damaged coefficients cannot overflow.
fn idct(block: &mut [i32; 64]) {
    let mut middle = [0i64; 64];
    assert!(block.iter().all(|v| v.unsigned_abs() < 1 << 31), "dequantized coefficients");
    for x in 0..8 {
        let mut column = [0i64; 8];
        for (k, value) in column.iter_mut().enumerate() {
            *value = i64::from(block[k * 8 + x]);
        }
        let mut out = [0i64; 8];
        transform(column, &mut out);
        for (k, value) in out.iter().enumerate() {
            middle[k * 8 + x] = *value;
        }
    }
    for y in 0..8 {
        let mut row = [0i64; 8];
        row.copy_from_slice(&middle[y * 8..y * 8 + 8]);
        let mut out = [0i64; 8];
        transform(row, &mut out);
        for (x, value) in out.iter().enumerate() {
            block[y * 8 + x] = ((value + 0x7f) >> 8).clamp(-(1 << 30), 1 << 30) as i32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A DC-only block is flat: the transform passes the DC through both passes and the row
    /// pass divides by 256 with rounding.
    #[test]
    fn a_dc_block_is_flat() {
        let mut block = [0i32; 64];
        block[0] = 256 * 100;
        idct(&mut block);
        assert!(block.iter().all(|v| *v == 100));
        let mut block = [0i32; 64];
        block[0] = 0x80;
        idct(&mut block);
        assert!(block.iter().all(|v| *v == 0), "0x80 + 0x7f is under 256");
    }

    /// The transform is linear in its input up to the shifts' rounding: doubling a large input
    /// doubles the output within the rounding of its five shifts.
    #[test]
    fn the_transform_is_nearly_linear() {
        let input = [4000, -3000, 2000, 1000, -500, 700, 300, -100];
        let mut single = [0; 8];
        transform(input, &mut single);
        let mut double = [0; 8];
        transform(input.map(|v| v * 2), &mut double);
        for (a, b) in single.iter().zip(double) {
            assert!((2 * a - b).abs() <= 8, "{a} {b}");
        }
    }
}
