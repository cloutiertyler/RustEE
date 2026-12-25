//! JPEG pictures, as the engine reads them: `GESurface::LoadJPG` (10036e18) hands the file to the
//! Independent JPEG Group's library (its messages are in the DLL, `jpeg_CreateDecompress` with
//! version 62) with every setting left at its default, then packs each decoded pixel as
//! `0xff << 24 | r << 16 | g << 8 | b` (`notes/interface.md` 11). The defaults are the accurate
//! integer inverse DCT and the JFIF colour conversion, so this decoder does the same arithmetic:
//! the slow-but-accurate integer IDCT (13 fractional bits in its constants, two extra bits kept
//! between its passes), the library's wrap-around range limit after it, and the colour tables
//! with 16 fractional bits and rounding.
//!
//! What the game ships is decoded, nothing more: 8-bit Huffman-coded frames, baseline or
//! progressive, of one (grey) or three (YCbCr) components without subsampling; progressive
//! files only with first scans (no successive approximation), as the campaigns' five
//! background pictures are (`data\Campaigns\*.ssa`, `BackgroundImage`); and baseline frames
//! whose luma is sampled 2 by 2 against 1 by 1 chroma, as the WON lobby's tile and banner are
//! (`Data\WONLobby Resources\Images`), their chroma brought up to size by the library's
//! default "fancy" upsampling (`h2v2_fancy_upsample`: a triangle filter, 3/4 of the nearer
//! sample and 1/4 of the next each way, edges repeated). Anything else is
//! [`JpegError::Unsupported`].
//!
//! No allocation: the caller gives a buffer for the coefficients ([`coefficient_count`] of
//! them, every block of every component, kept until the last scan) and one for the pixels.

use crate::index;

/// The most components a frame may have.
pub const COMPONENTS_MAX: u32 = 3;
/// The longest side accepted.
pub const SIDE_MAX: u32 = 4096;
/// Coefficients in a block.
const BLOCK: u32 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JpegError {
    /// The file ends inside a marker segment, or before its frame.
    Truncated,
    /// A feature outside what the game ships (see the module's comment).
    Unsupported,
    /// The data contradicts itself: a missing table, a bad code, a segment of the wrong size.
    Corrupt,
    /// A caller's buffer is smaller than the picture needs.
    Buffer,
}

/// A frame's size and components.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub components: u32,
    /// Whether the first component is sampled 2 by 2 (the others 1 by 1).
    pub subsampled: bool,
}

impl Frame {
    /// Blocks across and down of a picture without subsampling.
    pub fn blocks(&self) -> (u32, u32) {
        let blocks = (self.width.div_ceil(8), self.height.div_ceil(8));
        assert!(blocks.0 >= 1 && blocks.1 >= 1, "a picture has a block");
        assert!(blocks.0 * 8 >= self.width && blocks.1 * 8 >= self.height, "blocks cover it");
        blocks
    }

    /// A component's sampling factor each way: 2 for a subsampled frame's luma, else 1.
    fn factor(&self, component: u32) -> u32 {
        let factor = if self.subsampled && component == 0 { 2 } else { 1 };
        assert!(component < self.components, "a component of the frame");
        factor
    }

    /// The minimum coded units across and down: 16 pixels a side when subsampled, else 8.
    fn units(&self) -> (u32, u32) {
        if !self.subsampled {
            return self.blocks();
        }
        let units = (self.width.div_ceil(16), self.height.div_ceil(16));
        assert!(units.0 * 16 >= self.width && units.1 * 16 >= self.height, "units cover it");
        units
    }

    /// A component's blocks across and down, padded to whole units.
    fn component_blocks(&self, component: u32) -> (u32, u32) {
        let (across, down) = self.units();
        let factor = self.factor(component);
        assert!(factor == 1 || factor == 2, "one or two blocks a unit each way");
        assert!(across >= 1 && down >= 1, "a unit at least");
        (across * factor, down * factor)
    }

    /// Where a component's blocks start among the coefficients, in blocks.
    fn component_first(&self, component: u32) -> u32 {
        let first = (0..component)
            .map(|c| {
                let (across, down) = self.component_blocks(c);
                across * down
            })
            .sum();
        assert!(component == 0 || first > 0, "earlier components hold blocks");
        first
    }

    /// The sample columns and rows a component holds of the picture (`downsampled_width`).
    fn component_size(&self, component: u32) -> (u32, u32) {
        let factor = self.factor(component);
        let largest = if self.subsampled { 2 } else { 1 };
        let size =
            ((self.width * factor).div_ceil(largest), (self.height * factor).div_ceil(largest));
        assert!(size.0 >= 1 && size.1 >= 1, "a sample at least");
        size
    }
}

/// The coefficients [`decode`] needs room for: every block of every component.
pub fn coefficient_count(frame: &Frame) -> u32 {
    let count = frame.component_first(frame.components) * BLOCK;
    assert!(frame.components <= COMPONENTS_MAX, "a checked frame");
    assert!(count >= BLOCK, "at least one block");
    count
}

/// The zig-zag order: the `k`th coefficient coded is the block's `NATURAL[k]`th, row by row.
pub(crate) const NATURAL: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// One Huffman table, as canonical codes by length: the values in code order, and for each
/// length the largest code (−1 when none) and what turns a code into its value's place.
#[derive(Clone, Copy)]
struct Huffman {
    defined: bool,
    values: [u8; 256],
    value_count: u32,
    largest: [i32; 17],
    offset: [i32; 17],
}

impl Huffman {
    const EMPTY: Huffman = Huffman {
        defined: false,
        values: [0; 256],
        value_count: 0,
        largest: [-1; 17],
        offset: [0; 17],
    };

    /// The table from its sixteen counts by length and its values.
    fn new(counts: &[u8], values: &[u8]) -> Result<Huffman, JpegError> {
        assert_eq!(counts.len(), 16, "a count for each length");
        let total: u32 = counts.iter().map(|c| u32::from(*c)).sum();
        if total > 256 || index(total) != values.len() {
            return Err(JpegError::Corrupt);
        }
        let mut table = Huffman::EMPTY;
        table.values[..values.len()].copy_from_slice(values);
        let (mut code, mut place) = (0i32, 0i32);
        for length in 1..=16usize {
            let count = i32::from(counts[length - 1]);
            table.offset[length] = place - code;
            code += count;
            place += count;
            table.largest[length] = if count == 0 { -1 } else { code - 1 };
            if code > 1 << length {
                return Err(JpegError::Corrupt);
            }
            code <<= 1;
        }
        table.defined = true;
        table.value_count = total;
        assert!(table.largest[16] < 1 << 16, "codes of 16 bits at most");
        assert!(place == i32::try_from(total).expect("at most 256"), "every value placed");
        Ok(table)
    }

    /// The next value coded in `bits`.
    fn decode(&self, bits: &mut Bits<'_>) -> Result<u8, JpegError> {
        assert!(self.defined, "a scan checks its tables");
        let mut code = i32::try_from(bits.take(1)).expect("a bit");
        for length in 1..=16usize {
            if code <= self.largest[length] {
                let place =
                    u32::try_from(code + self.offset[length]).map_err(|_| JpegError::Corrupt)?;
                assert!(place < self.value_count, "a canonical code names a value");
                return Ok(self.values[index(place)]);
            }
            code = (code << 1) | i32::try_from(bits.take(1)).expect("a bit");
        }
        assert!(self.value_count <= 256, "a byte's values at most");
        Err(JpegError::Corrupt)
    }
}

/// The entropy-coded data of a scan, read a bit at a time. Stuffed zero bytes after 0xff are
/// dropped; at a marker (or the end of the file) the reader supplies zero bits, as the library
/// does.
struct Bits<'a> {
    data: &'a [u8],
    at: u32,
    buffer: u32,
    count: u32,
    marker: bool,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8], at: u32) -> Bits<'a> {
        assert!(index(at) <= data.len(), "inside the file");
        let bits = Bits { data, at, buffer: 0, count: 0, marker: false };
        assert!(bits.count == 0, "nothing buffered");
        bits
    }

    /// Tops the buffer up to more than 24 bits.
    fn fill(&mut self) {
        for _ in 0..4 {
            if self.count > 24 {
                break;
            }
            let mut byte = 0;
            if !self.marker && index(self.at) < self.data.len() {
                byte = self.data[index(self.at)];
                let next = self.data.get(index(self.at) + 1).copied().unwrap_or(0);
                if byte != 0xff {
                    self.at += 1;
                } else if next == 0 {
                    self.at += 2;
                } else {
                    self.marker = true;
                    byte = 0;
                }
            }
            self.buffer = (self.buffer << 8) | u32::from(byte);
            self.count += 8;
        }
        assert!(self.count <= 32, "a word of bits");
        assert!(self.count > 24, "room for a code of 16 bits and more");
    }

    /// The next `count` bits (at most 16), the first in the highest place.
    fn take(&mut self, count: u32) -> u32 {
        assert!((1..=16).contains(&count), "a code's length at most");
        if self.count < count {
            self.fill();
        }
        self.count -= count;
        let value = (self.buffer >> self.count) & ((1 << count) - 1);
        self.buffer &= 1u32.checked_shl(self.count).unwrap_or(0).wrapping_sub(1);
        assert!(value < 1 << count, "fits its bits");
        value
    }

    /// A value of `size` bits, signed as the format extends it.
    fn receive(&mut self, size: u32) -> Result<i32, JpegError> {
        if size > 16 {
            return Err(JpegError::Corrupt);
        }
        if size == 0 {
            return Ok(0);
        }
        let raw = i32::try_from(self.take(size)).expect("16 bits");
        assert!(raw < 1 << size, "a value of its size");
        let extended = if raw < 1 << (size - 1) { raw - (1 << size) + 1 } else { raw };
        assert!(extended.unsigned_abs() < 1 << size, "within its size");
        Ok(extended)
    }

    /// At a restart: drops the buffered bits, skips any stray bytes before the marker (the
    /// library warns and skips them too) and steps over the marker `RSTn`.
    fn restart(&mut self) -> Result<(), JpegError> {
        self.buffer = 0;
        self.count = 0;
        self.marker = false;
        let mut at = index(self.at);
        for _ in 0..self.data.len() {
            if at + 1 >= self.data.len() || self.data[at] == 0xff && self.data[at + 1] != 0 {
                break;
            }
            at += 1;
        }
        self.at = u32::try_from(at).expect("inside the file");
        let found = self.data.get(at..at + 2).ok_or(JpegError::Truncated)?;
        if found[0] != 0xff || !(0xd0..=0xd7).contains(&found[1]) {
            return Err(JpegError::Corrupt);
        }
        self.at += 2;
        assert!(index(self.at) <= self.data.len(), "inside the file");
        assert!(self.count == 0 && !self.marker, "a fresh start");
        Ok(())
    }
}

/// What the markers before a scan set: the frame, the tables and the restart interval.
struct Decoder {
    frame: Frame,
    progressive: bool,
    identifiers: [u8; 3],
    quantizer_of: [u8; 3],
    quantizers: [[u16; 64]; 4],
    dc_tables: [Huffman; 4],
    ac_tables: [Huffman; 4],
    restart_interval: u32,
}

/// One scan's header: its components (by place in the frame) and their tables, the band of
/// coefficients it codes and the shift applied to them.
struct Scan {
    count: u32,
    components: [u8; 3],
    dc: [u8; 3],
    ac: [u8; 3],
    start: u32,
    end: u32,
    shift: u32,
    /// The shift the band was coded with before this scan, nonzero in a refinement.
    high: u32,
}

/// Reads only the frame's header: its size and components.
pub fn frame(bytes: &[u8]) -> Result<Frame, JpegError> {
    let mut decoder = Decoder::new();
    let mut at = start(bytes)?;
    for _ in 0..bytes.len() {
        let (marker, body, next) = segment(bytes, at)?;
        if matches!(marker, 0xc0..=0xc2) {
            decoder.read_frame(marker, body)?;
            assert!(decoder.frame.width >= 1, "a read frame");
            assert!(decoder.frame.components <= COMPONENTS_MAX, "a checked frame");
            return Ok(decoder.frame);
        }
        if marker == 0xda || marker == 0xd9 {
            return Err(JpegError::Corrupt);
        }
        at = next;
    }
    Err(JpegError::Truncated)
}

/// Decodes the picture into `pixels`, `width × height` of them row by row from the top, each
/// `0xffRRGGBB`, using `coefficients` (at least [`coefficient_count`]) as working space.
pub fn decode(
    bytes: &[u8],
    coefficients: &mut [i16],
    pixels: &mut [u32],
) -> Result<Frame, JpegError> {
    let mut decoder = Decoder::new();
    let mut at = start(bytes)?;
    let mut scanned = false;
    for _ in 0..bytes.len() {
        let (marker, body, next) = segment(bytes, at)?;
        at = next;
        match marker {
            0xd9 => break,
            0xc0..=0xc2 => {
                decoder.read_frame(marker, body)?;
                let needed = index(coefficient_count(&decoder.frame));
                let shown = index(decoder.frame.width * decoder.frame.height);
                if coefficients.len() < needed || pixels.len() < shown {
                    return Err(JpegError::Buffer);
                }
                coefficients[..needed].fill(0);
            }
            0xc4 => decoder.read_huffman(body)?,
            0xc3 | 0xc5..=0xcf => return Err(JpegError::Unsupported),
            0xdb => decoder.read_quantizers(body)?,
            0xdd => decoder.restart_interval = u32::from(half(body, 0)?),
            0xda => {
                if decoder.frame.width == 0 {
                    return Err(JpegError::Corrupt);
                }
                let scan = decoder.read_scan(body)?;
                at = decoder.decode_scan(&scan, bytes, at, coefficients)?;
                scanned = true;
            }
            _ => {}
        }
    }
    if !scanned {
        return Err(JpegError::Truncated);
    }
    assert!(index(coefficient_count(&decoder.frame)) <= coefficients.len(), "checked");
    decoder.output(coefficients, pixels);
    assert!(decoder.frame.width >= 1 && decoder.frame.height >= 1, "a decoded frame");
    Ok(decoder.frame)
}

/// The offset after the start-of-image marker.
fn start(bytes: &[u8]) -> Result<u32, JpegError> {
    if bytes.len() < 4 {
        return Err(JpegError::Truncated);
    }
    if bytes[0] != 0xff || bytes[1] != 0xd8 {
        return Err(JpegError::Unsupported);
    }
    if u32::try_from(bytes.len()).is_err() {
        return Err(JpegError::Unsupported);
    }
    assert!(bytes.len() >= 4, "past the start marker");
    assert!(bytes[1] == 0xd8, "a start of image");
    Ok(2)
}

/// The marker at `at` (fill bytes skipped), its segment's body (empty for markers without
/// one) and the offset after it.
fn segment(bytes: &[u8], at: u32) -> Result<(u8, &[u8], u32), JpegError> {
    let mut at = at;
    for _ in 0..bytes.len() {
        if bytes.get(index(at)) != Some(&0xff) || bytes.get(index(at) + 1) != Some(&0xff) {
            break;
        }
        at += 1;
    }
    let found = bytes.get(index(at)..index(at) + 2).ok_or(JpegError::Truncated)?;
    if found[0] != 0xff {
        return Err(JpegError::Corrupt);
    }
    let marker = found[1];
    if marker == 0xd9 || marker == 0xd8 || (0xd0..=0xd7).contains(&marker) {
        return Ok((marker, &[], at + 2));
    }
    let length = u32::from(half(bytes, at + 2)?);
    if length < 2 {
        return Err(JpegError::Corrupt);
    }
    let end = at + 2 + length;
    let body = bytes.get(index(at + 4)..index(end)).ok_or(JpegError::Truncated)?;
    assert_eq!(body.len(), index(length - 2), "the segment's length");
    assert!(end > at, "forward");
    Ok((marker, body, end))
}

/// The big-endian 16-bit field at `at`.
fn half(bytes: &[u8], at: u32) -> Result<u16, JpegError> {
    let field = bytes.get(index(at)..index(at) + 2).ok_or(JpegError::Truncated)?;
    assert_eq!(field.len(), 2);
    assert!(index(at) + 2 <= bytes.len(), "inside");
    Ok(u16::from_be_bytes([field[0], field[1]]))
}

impl Decoder {
    fn new() -> Decoder {
        let decoder = Decoder {
            frame: Frame { width: 0, height: 0, components: 0, subsampled: false },
            progressive: false,
            identifiers: [0; 3],
            quantizer_of: [0; 3],
            quantizers: [[0; 64]; 4],
            dc_tables: [Huffman::EMPTY; 4],
            ac_tables: [Huffman::EMPTY; 4],
            restart_interval: 0,
        };
        assert!(decoder.frame.components == 0, "no frame yet");
        assert!(!decoder.dc_tables[0].defined, "no tables yet");
        decoder
    }

    /// A start-of-frame segment: baseline (0xc0), extended (0xc1) or progressive (0xc2).
    fn read_frame(&mut self, marker: u8, body: &[u8]) -> Result<(), JpegError> {
        assert!(matches!(marker, 0xc0..=0xc2), "a Huffman frame");
        if self.frame.width != 0 {
            return Err(JpegError::Corrupt);
        }
        let header = body.get(..6).ok_or(JpegError::Truncated)?;
        let (height, width) = (u32::from(half(body, 1)?), u32::from(half(body, 3)?));
        let components = u32::from(header[5]);
        if header[0] != 8 || !matches!(components, 1 | 3) {
            return Err(JpegError::Unsupported);
        }
        if !(1..=SIDE_MAX).contains(&width) || !(1..=SIDE_MAX).contains(&height) {
            return Err(JpegError::Unsupported);
        }
        if body.len() != index(6 + 3 * components) {
            return Err(JpegError::Corrupt);
        }
        // Luma 2 by 2 against chroma 1 by 1, baseline only; otherwise nothing subsampled.
        let sampling: [u8; 3] =
            core::array::from_fn(|i| body.get(7 + 3 * i).copied().unwrap_or(0x11));
        let subsampled = components == 3 && sampling == [0x22, 0x11, 0x11];
        for (place, component) in body[6..].chunks_exact(3).enumerate() {
            if component[1] != 0x11 && !subsampled {
                return Err(JpegError::Unsupported);
            }
            if component[2] > 3 {
                return Err(JpegError::Corrupt);
            }
            self.identifiers[place] = component[0];
            self.quantizer_of[place] = component[2];
        }
        self.frame = Frame { width, height, components, subsampled };
        self.progressive = marker == 0xc2;
        assert!(self.frame.components <= COMPONENTS_MAX, "checked above");
        assert!(self.frame.width <= SIDE_MAX && self.frame.height <= SIDE_MAX, "a bounded side");
        Ok(())
    }

    /// A segment of Huffman tables.
    fn read_huffman(&mut self, body: &[u8]) -> Result<(), JpegError> {
        let mut at = 0usize;
        for _ in 0..8 {
            if at == body.len() {
                return Ok(());
            }
            let header = body.get(at..at + 17).ok_or(JpegError::Truncated)?;
            let (class, slot) = (header[0] >> 4, usize::from(header[0] & 0x0f));
            let total: usize = header[1..].iter().map(|c| usize::from(*c)).sum();
            let values = body.get(at + 17..at + 17 + total).ok_or(JpegError::Truncated)?;
            if class > 1 || slot > 3 {
                return Err(JpegError::Corrupt);
            }
            let table = Huffman::new(&header[1..], values)?;
            if class == 0 {
                self.dc_tables[slot] = table;
            } else {
                self.ac_tables[slot] = table;
            }
            at += 17 + total;
        }
        assert!(at <= body.len(), "inside the segment");
        assert!(at >= 8 * 17 || at == body.len() || body.len() < 17, "eight tables read");
        if at == body.len() { Ok(()) } else { Err(JpegError::Corrupt) }
    }

    /// A segment of quantization tables, kept in natural order.
    fn read_quantizers(&mut self, body: &[u8]) -> Result<(), JpegError> {
        let mut at = 0usize;
        for _ in 0..4 {
            if at == body.len() {
                return Ok(());
            }
            let (wide, slot) = (body[at] >> 4, usize::from(body[at] & 0x0f));
            if wide > 1 || slot > 3 {
                return Err(JpegError::Corrupt);
            }
            let width = 1 + usize::from(wide);
            let values = body.get(at + 1..at + 1 + 64 * width).ok_or(JpegError::Truncated)?;
            for (k, natural) in NATURAL.iter().enumerate() {
                let value = if wide == 1 {
                    u16::from_be_bytes([values[2 * k], values[2 * k + 1]])
                } else {
                    u16::from(values[k])
                };
                self.quantizers[slot][usize::from(*natural)] = value;
            }
            at += 1 + 64 * width;
        }
        assert!(at <= body.len(), "inside the segment");
        assert!(at >= 4 * 65 || at == body.len(), "four tables read");
        if at == body.len() { Ok(()) } else { Err(JpegError::Corrupt) }
    }

    /// A start-of-scan segment, checked against the frame and the tables.
    fn read_scan(&self, body: &[u8]) -> Result<Scan, JpegError> {
        let count = u32::from(*body.first().ok_or(JpegError::Truncated)?);
        if count == 0 || count > self.frame.components || body.len() != index(4 + 2 * count) {
            return Err(JpegError::Corrupt);
        }
        let mut scan = Scan {
            count,
            components: [0; 3],
            dc: [0; 3],
            ac: [0; 3],
            start: 0,
            end: 63,
            shift: 0,
            high: 0,
        };
        for (place, selector) in body[1..index(1 + 2 * count)].chunks_exact(2).enumerate() {
            let component = self.identifiers[..index(self.frame.components)]
                .iter()
                .position(|i| *i == selector[0])
                .ok_or(JpegError::Corrupt)?;
            scan.components[place] = u8::try_from(component).expect("three components");
            scan.dc[place] = selector[1] >> 4;
            scan.ac[place] = selector[1] & 0x0f;
            if scan.dc[place] > 3 || scan.ac[place] > 3 {
                return Err(JpegError::Corrupt);
            }
        }
        let tail = &body[index(1 + 2 * count)..];
        let (start, end, approximation) = (u32::from(tail[0]), u32::from(tail[1]), tail[2]);
        scan.start = start;
        scan.end = end;
        scan.shift = u32::from(approximation & 0x0f);
        scan.high = u32::from(approximation >> 4);
        self.check_scan(&scan, approximation >> 4)?;
        assert!(scan.end <= 63 && scan.start <= scan.end, "a band of the block");
        assert!(
            scan.components[..index(count)].iter().all(|c| u32::from(*c) < self.frame.components)
        );
        Ok(scan)
    }

    /// Refuses what this decoder does not do, and scans whose tables are missing.
    fn check_scan(&self, scan: &Scan, high: u8) -> Result<(), JpegError> {
        let band_ok = if self.progressive {
            (scan.start == 0 && scan.end == 0)
                || (scan.start >= 1 && scan.end <= 63 && scan.count == 1)
        } else {
            scan.start == 0 && scan.end == 63 && scan.shift == 0
        };
        if scan.start > scan.end || scan.end > 63 || scan.shift > 13 {
            return Err(JpegError::Corrupt);
        }
        let refined = high == 0 || (self.progressive && u32::from(high) == scan.shift + 1);
        if !band_ok || !refined {
            return Err(JpegError::Unsupported);
        }
        for place in 0..index(scan.count) {
            let needs_dc = scan.start == 0;
            let needs_ac = scan.end > 0;
            if (needs_dc && !self.dc_tables[usize::from(scan.dc[place])].defined)
                || (needs_ac && !self.ac_tables[usize::from(scan.ac[place])].defined)
            {
                return Err(JpegError::Corrupt);
            }
        }
        assert!(scan.count >= 1, "a component");
        assert!(self.progressive || high == 0, "refinements are progressive");
        Ok(())
    }

    /// Decodes one scan's entropy-coded data from `at` into the coefficients; returns where its
    /// data ends.
    fn decode_scan(
        &self,
        scan: &Scan,
        bytes: &[u8],
        at: u32,
        coefficients: &mut [i16],
    ) -> Result<u32, JpegError> {
        // An interleaved scan walks units, each holding every component's blocks; a scan of
        // one component walks that component's own blocks.
        let interleaved = scan.count > 1;
        let (across, down) = if interleaved {
            self.frame.units()
        } else {
            let (width, height) = self.frame.component_size(u32::from(scan.components[0]));
            (width.div_ceil(8), height.div_ceil(8))
        };
        let mut bits = Bits::new(bytes, at);
        let mut predictions = [0i32; 3];
        let mut end_of_bands = 0u32;
        let mut until_restart = self.restart_interval;
        for unit in 0..across * down {
            if self.restart_interval != 0 {
                if until_restart == 0 {
                    bits.restart()?;
                    predictions = [0; 3];
                    end_of_bands = 0;
                    until_restart = self.restart_interval;
                }
                until_restart -= 1;
            }
            let (x, y) = (unit % across, unit / across);
            #[allow(clippy::needless_range_loop, reason = "the place indexes four tables")]
            for place in 0..index(scan.count) {
                let component = u32::from(scan.components[place]);
                let factor = if interleaved { self.frame.factor(component) } else { 1 };
                let (blocks_across, _) = self.frame.component_blocks(component);
                let tables = (
                    &self.dc_tables[usize::from(scan.dc[place])],
                    &self.ac_tables[usize::from(scan.ac[place])],
                );
                for inner in 0..factor * factor {
                    let (column, row) = (x * factor + inner % factor, y * factor + inner / factor);
                    let number =
                        self.frame.component_first(component) + row * blocks_across + column;
                    let first = index(number * BLOCK);
                    let block = &mut coefficients[first..first + 64];
                    let prediction = &mut predictions[place];
                    if !self.progressive {
                        sequential_block(&mut bits, tables, prediction, block)?;
                    } else if scan.start == 0 && scan.high != 0 {
                        dc_refine(&mut bits, scan.shift, block);
                    } else if scan.start == 0 {
                        dc_first(&mut bits, tables.0, (prediction, scan.shift), block)?;
                    } else if scan.high != 0 {
                        ac_refine(&mut bits, tables.1, scan, &mut end_of_bands, block)?;
                    } else {
                        ac_first(&mut bits, tables.1, scan, &mut end_of_bands, block)?;
                    }
                }
            }
        }
        let after = next_marker(bytes, bits.at);
        assert!(after >= at, "forward");
        assert!(index(after) <= bytes.len(), "inside the file");
        Ok(after)
    }

    /// Every block through the inverse DCT, then every pixel through the colour conversion.
    fn output(&self, coefficients: &mut [i16], pixels: &mut [u32]) {
        if self.frame.subsampled {
            self.output_subsampled(coefficients, pixels);
            return;
        }
        let (across, down) = self.frame.blocks();
        let components = index(self.frame.components);
        let mut samples = [[0u8; 64]; 3];
        for unit in 0..across * down {
            let (x, y) = (unit % across, unit / across);
            for (component, block) in samples.iter_mut().enumerate().take(components) {
                let number = u32::try_from(component).expect("three components");
                let first = index(((number * down + y) * across + x) * BLOCK);
                let quantizer = &self.quantizers[usize::from(self.quantizer_of[component])];
                inverse_dct(&coefficients[first..first + 64], quantizer, block);
            }
            for row in 0..8u32 {
                let line = y * 8 + row;
                if line >= self.frame.height {
                    break;
                }
                for column in 0..8u32 {
                    let along = x * 8 + column;
                    if along >= self.frame.width {
                        break;
                    }
                    let at = index(row * 8 + column);
                    let colour = if components == 1 {
                        let grey = u32::from(samples[0][at]);
                        grey << 16 | grey << 8 | grey
                    } else {
                        rgb(samples[0][at], samples[1][at], samples[2][at])
                    };
                    pixels[index(line * self.frame.width + along)] = 0xff00_0000 | colour;
                }
            }
        }
        assert!(components >= 1, "a component");
        assert!(
            pixels.len() >= index(self.frame.width * self.frame.height),
            "checked at the frame"
        );
    }

    /// A subsampled frame: each block through the inverse DCT into its own coefficients'
    /// place (the samples replace them, row by row), then each pixel's luma with its chroma
    /// brought up by the triangle filter.
    fn output_subsampled(&self, coefficients: &mut [i16], pixels: &mut [u32]) {
        let mut samples = [0u8; 64];
        for component in 0..self.frame.components {
            let (across, down) = self.frame.component_blocks(component);
            let quantizer = &self.quantizers[usize::from(self.quantizer_of[index(component)])];
            for number in 0..across * down {
                let first = index((self.frame.component_first(component) + number) * BLOCK);
                let block = &mut coefficients[first..first + 64];
                inverse_dct(block, quantizer, &mut samples);
                for (slot, sample) in block.iter_mut().zip(samples) {
                    *slot = i16::from(sample);
                }
            }
        }
        let sample = |component: u32, (column, row): (u32, u32)| -> i32 {
            let (across, _) = self.frame.component_blocks(component);
            let block = self.frame.component_first(component) + (row / 8) * across + column / 8;
            i32::from(coefficients[index(block * BLOCK + (row % 8) * 8 + column % 8)])
        };
        let (chroma_width, chroma_height) = self.frame.component_size(1);
        for line in 0..self.frame.height {
            // The chroma row and the nearer neighbour row, edges repeated.
            let row = line / 2;
            let other = if line % 2 == 0 {
                row.saturating_sub(1)
            } else {
                (row + 1).min(chroma_height - 1)
            };
            for along in 0..self.frame.width {
                let column = along / 2;
                let up = |component: u32| -> u8 {
                    let sum =
                        |c: u32| 3 * sample(component, (c, row)) + sample(component, (c, other));
                    let this = sum(column);
                    let value = if along % 2 == 0 {
                        if column == 0 {
                            (this * 4 + 8) >> 4
                        } else {
                            (this * 3 + sum(column - 1) + 8) >> 4
                        }
                    } else if column + 1 >= chroma_width {
                        (this * 4 + 7) >> 4
                    } else {
                        (this * 3 + sum(column + 1) + 7) >> 4
                    };
                    u8::try_from(value).expect("a weighted mean of samples")
                };
                let luma = u8::try_from(sample(0, (along, line))).expect("a sample");
                let colour = rgb(luma, up(1), up(2));
                pixels[index(line * self.frame.width + along)] = 0xff00_0000 | colour;
            }
        }
        assert!(self.frame.components == 3, "luma and two chroma");
        assert!(chroma_width * 2 >= self.frame.width, "chroma covers half the width");
    }
}

/// The offset of the next marker other than a restart, from `at` (the end of the file if none).
fn next_marker(bytes: &[u8], at: u32) -> u32 {
    let mut found = index(at);
    for _ in 0..bytes.len() {
        if found + 1 >= bytes.len() {
            return u32::try_from(bytes.len()).expect("checked at the start");
        }
        let next = bytes[found + 1];
        if bytes[found] == 0xff && next != 0 && next != 0xff && !(0xd0..=0xd7).contains(&next) {
            break;
        }
        found += 1;
    }
    let offset = u32::try_from(found).expect("checked at the start");
    assert!(offset >= at, "forward");
    assert!(found <= bytes.len(), "inside the file");
    offset
}

/// A baseline block: its DC difference, then its run-length coded AC coefficients.
fn sequential_block(
    bits: &mut Bits<'_>,
    (dc, ac): (&Huffman, &Huffman),
    prediction: &mut i32,
    block: &mut [i16],
) -> Result<(), JpegError> {
    assert_eq!(block.len(), 64, "a block");
    let size = u32::from(dc.decode(bits)?);
    *prediction = prediction.wrapping_add(bits.receive(size)?);
    #[allow(clippy::cast_possible_truncation, reason = "the library keeps 16-bit coefficients")]
    let value = *prediction as i16;
    block[0] = value;
    let mut k = 1u32;
    for _ in 0..63 {
        if k > 63 {
            break;
        }
        let symbol = ac.decode(bits)?;
        let (run, size) = (u32::from(symbol >> 4), u32::from(symbol & 0x0f));
        if size == 0 {
            if run != 15 {
                break;
            }
            k += 16;
            continue;
        }
        k += run;
        if k > 63 {
            return Err(JpegError::Corrupt);
        }
        #[allow(clippy::cast_possible_truncation, reason = "16-bit coefficients")]
        let coefficient = bits.receive(size)? as i16;
        block[usize::from(NATURAL[index(k)])] = coefficient;
        k += 1;
    }
    assert!(k <= 64 + 16, "bounded by the block");
    Ok(())
}

/// A progressive first DC scan's block: the DC difference, shifted up by the scan's `shift`.
fn dc_first(
    bits: &mut Bits<'_>,
    dc: &Huffman,
    (prediction, shift): (&mut i32, u32),
    block: &mut [i16],
) -> Result<(), JpegError> {
    assert_eq!(block.len(), 64, "a block");
    assert!(shift <= 13, "a checked shift");
    let size = u32::from(dc.decode(bits)?);
    *prediction = prediction.wrapping_add(bits.receive(size)?);
    #[allow(clippy::cast_possible_truncation, reason = "16-bit coefficients")]
    let value = (*prediction << shift) as i16;
    block[0] = value;
    assert!(size <= 16, "a received size");
    Ok(())
}

/// A progressive DC refinement's block: one more bit of the coefficient, at `shift`.
fn dc_refine(bits: &mut Bits<'_>, shift: u32, block: &mut [i16]) {
    assert_eq!(block.len(), 64, "a block");
    assert!(shift <= 13, "a checked shift");
    if bits.take(1) != 0 {
        block[0] |= 1 << shift;
    }
}

/// One correction bit for a coefficient that is already nonzero: when set and the coefficient
/// lacks the bit, it grows by one step away from zero (`decode_mcu_AC_refine`'s inner step).
fn refine_coefficient(bits: &mut Bits<'_>, coefficient: &mut i16, step: i16) {
    if bits.take(1) != 0 && *coefficient & step == 0 {
        *coefficient += if *coefficient >= 0 { step } else { -step };
    }
}

/// A progressive AC refinement's block (Ah > 0): the band's known coefficients get their next
/// bit, and the newly nonzero ones, magnitude one step, are placed after their runs of zeros;
/// as in the Independent JPEG Group's library, the run counts only zero coefficients.
fn ac_refine(
    bits: &mut Bits<'_>,
    ac: &Huffman,
    scan: &Scan,
    end_of_bands: &mut u32,
    block: &mut [i16],
) -> Result<(), JpegError> {
    assert_eq!(block.len(), 64, "a block");
    assert!(scan.start >= 1 && scan.end <= 63 && scan.shift <= 13, "an AC band");
    let step: i16 = 1 << scan.shift;
    let mut k = scan.start;
    if *end_of_bands == 0 {
        while k <= scan.end {
            let symbol = ac.decode(bits)?;
            let (mut run, size) = (i32::from(symbol >> 4), u32::from(symbol & 0x0f));
            let mut new_value = 0i16;
            if size != 0 {
                if size != 1 {
                    return Err(JpegError::Corrupt);
                }
                new_value = if bits.take(1) != 0 { step } else { -step };
            } else if run != 15 {
                *end_of_bands = 1 << run;
                if run > 0 {
                    *end_of_bands += bits.take(u32::try_from(run).unwrap_or(1));
                }
                break;
            }
            while k <= scan.end {
                let place = usize::from(NATURAL[index(k)]);
                if block[place] != 0 {
                    refine_coefficient(bits, &mut block[place], step);
                } else {
                    run -= 1;
                    if run < 0 {
                        break;
                    }
                }
                k += 1;
            }
            if new_value != 0 {
                if k > 63 {
                    return Err(JpegError::Corrupt);
                }
                block[usize::from(NATURAL[index(k)])] = new_value;
            }
            k += 1;
        }
    }
    if *end_of_bands > 0 {
        while k <= scan.end {
            let place = usize::from(NATURAL[index(k)]);
            if block[place] != 0 {
                refine_coefficient(bits, &mut block[place], step);
            }
            k += 1;
        }
        *end_of_bands -= 1;
    }
    assert!(k <= 64 + 16, "bounded by the block");
    Ok(())
}

/// A progressive first AC scan's block: the band's coefficients, or a step of a run of blocks
/// with none left (`end_of_bands`).
fn ac_first(
    bits: &mut Bits<'_>,
    ac: &Huffman,
    scan: &Scan,
    end_of_bands: &mut u32,
    block: &mut [i16],
) -> Result<(), JpegError> {
    assert_eq!(block.len(), 64, "a block");
    assert!(scan.start >= 1 && scan.end <= 63, "an AC band");
    if *end_of_bands > 0 {
        *end_of_bands -= 1;
        return Ok(());
    }
    let mut k = scan.start;
    for _ in 0..64 {
        if k > scan.end {
            break;
        }
        let symbol = ac.decode(bits)?;
        let (run, size) = (u32::from(symbol >> 4), u32::from(symbol & 0x0f));
        if size == 0 {
            if run != 15 {
                *end_of_bands = (1 << run) - 1;
                if run > 0 {
                    *end_of_bands += bits.take(run);
                }
                break;
            }
            k += 16;
            continue;
        }
        k += run;
        if k > 63 {
            return Err(JpegError::Corrupt);
        }
        #[allow(clippy::cast_possible_truncation, reason = "16-bit coefficients")]
        let coefficient = (bits.receive(size)? << scan.shift) as i16;
        block[usize::from(NATURAL[index(k)])] = coefficient;
        k += 1;
    }
    assert!(k <= 64 + 16, "bounded by the block");
    Ok(())
}

/// The accurate integer IDCT's constants: each multiplier times 2^13, rounded.
const CONST_BITS: u32 = 13;
const PASS1_BITS: u32 = 2;
const FIX_0_298631336: i64 = 2446;
const FIX_0_390180644: i64 = 3196;
const FIX_0_541196100: i64 = 4433;
const FIX_0_765366865: i64 = 6270;
const FIX_0_899976223: i64 = 7373;
const FIX_1_175875602: i64 = 9633;
const FIX_1_501321110: i64 = 12299;
const FIX_1_847759065: i64 = 15137;
const FIX_1_961570560: i64 = 16069;
const FIX_2_053119869: i64 = 16819;
const FIX_2_562915447: i64 = 20995;
const FIX_3_072711026: i64 = 25172;
const _: () = assert!(FIX_0_298631336 < FIX_3_072711026 && CONST_BITS + PASS1_BITS + 3 < 31);

/// `value` divided by 2^`shift`, rounded half up.
fn descale(value: i64, shift: u32) -> i64 {
    assert!((1..32).contains(&shift), "a shift");
    assert!(value.unsigned_abs() < 1 << 62, "no overflow in the rounding");
    (value + (1 << (shift - 1))) >> shift
}

/// The library's limit after the IDCT: the value plus 128, clamped, with the input taken modulo
/// 1024 first (values past ±512 wrap, as its table does).
fn range_limit(value: i64) -> u8 {
    #[allow(clippy::cast_sign_loss, reason = "masked to ten bits")]
    let wrapped = (value & 1023) as u32;
    let limited = match wrapped {
        0..128 => wrapped + 128,
        128..512 => 255,
        512..896 => 0,
        _ => wrapped - 896,
    };
    assert!(limited <= 255, "a sample");
    assert!(wrapped < 1024, "ten bits");
    u8::try_from(limited).expect("a sample")
}

/// The even and odd halves of the 8-point IDCT on `input` (dequantized, in its eight places),
/// returning the four sums and four differences' pairs before descaling: output `i` is
/// `even[i] + odd[i]` and output `7 - i` is `even[i] - odd[i]`.
fn idct_halves(input: [i64; 8], even_shift: u32) -> ([i64; 4], [i64; 4]) {
    let (z2, z3) = (input[2], input[6]);
    let z1 = (z2 + z3) * FIX_0_541196100;
    let tmp2 = z1 + z3 * -FIX_1_847759065;
    let tmp3 = z1 + z2 * FIX_0_765366865;
    let tmp0 = (input[0] + input[4]) << even_shift;
    let tmp1 = (input[0] - input[4]) << even_shift;
    let even = [tmp0 + tmp3, tmp1 + tmp2, tmp1 - tmp2, tmp0 - tmp3];
    let (mut t0, mut t1, mut t2, mut t3) = (input[7], input[5], input[3], input[1]);
    let (mut z1, mut z2, mut z3, mut z4) = (t0 + t3, t1 + t2, t0 + t2, t1 + t3);
    let z5 = (z3 + z4) * FIX_1_175875602;
    t0 *= FIX_0_298631336;
    t1 *= FIX_2_053119869;
    t2 *= FIX_3_072711026;
    t3 *= FIX_1_501321110;
    z1 *= -FIX_0_899976223;
    z2 *= -FIX_2_562915447;
    z3 = z3 * -FIX_1_961570560 + z5;
    z4 = z4 * -FIX_0_390180644 + z5;
    let odd = [t3 + z1 + z4, t2 + z2 + z3, t1 + z2 + z4, t0 + z1 + z3];
    assert!(even.iter().chain(&odd).all(|v| v.unsigned_abs() < 1 << 62), "within range");
    assert!(even_shift == CONST_BITS, "the even half at the odd half's scale");
    (even, odd)
}

/// The inverse DCT of one block (natural order) dequantized by `quantizer`, into samples.
fn inverse_dct(block: &[i16], quantizer: &[u16; 64], samples: &mut [u8; 64]) {
    assert_eq!(block.len(), 64, "a block");
    let mut workspace = [0i64; 64];
    for column in 0..8 {
        let input: [i64; 8] = core::array::from_fn(|row| {
            i64::from(block[row * 8 + column]) * i64::from(quantizer[row * 8 + column])
        });
        if input[1..].iter().all(|v| *v == 0) {
            for row in 0..8 {
                workspace[row * 8 + column] = input[0] << PASS1_BITS;
            }
            continue;
        }
        let (even, odd) = idct_halves(input, CONST_BITS);
        for i in 0..4 {
            workspace[i * 8 + column] = descale(even[i] + odd[i], CONST_BITS - PASS1_BITS);
            workspace[(7 - i) * 8 + column] = descale(even[i] - odd[i], CONST_BITS - PASS1_BITS);
        }
    }
    let shift = CONST_BITS + PASS1_BITS + 3;
    for row in 0..8 {
        let input: [i64; 8] = core::array::from_fn(|column| workspace[row * 8 + column]);
        if input[1..].iter().all(|v| *v == 0) {
            let value = range_limit(descale(input[0], PASS1_BITS + 3));
            samples[row * 8..row * 8 + 8].fill(value);
            continue;
        }
        let (even, odd) = idct_halves(input, CONST_BITS);
        for i in 0..4 {
            samples[row * 8 + i] = range_limit(descale(even[i] + odd[i], shift));
            samples[row * 8 + 7 - i] = range_limit(descale(even[i] - odd[i], shift));
        }
    }
    assert!(shift == 18, "13 + 2 + 3");
}

/// The JFIF conversion with the library's tables: 16 fractional bits, rounded, the results
/// clamped to 0..=255. Returns `r << 16 | g << 8 | b`.
fn rgb(luma: u8, blue: u8, red: u8) -> u32 {
    const HALF: i32 = 1 << 15;
    let (y, cb, cr) = (i32::from(luma), i32::from(blue) - 128, i32::from(red) - 128);
    let r = y + ((91_881 * cr + HALF) >> 16);
    let g = y + ((-22_554 * cb + HALF - 46_802 * cr) >> 16);
    let b = y + ((116_130 * cb + HALF) >> 16);
    assert!(cb.abs() <= 128 && cr.abs() <= 128, "centred chroma");
    let clamp = |v: i32| u32::try_from(v.clamp(0, 255)).expect("clamped");
    let packed = clamp(r) << 16 | clamp(g) << 8 | clamp(b);
    assert!(packed >> 24 == 0, "three channels");
    packed
}

#[cfg(test)]
mod tests;
