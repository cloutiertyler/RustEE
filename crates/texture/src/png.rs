//! PNG pictures, as the WON lobby's skins and icons are stored (`Data\WONLobby Resources\Skin`,
//! `Icons`, `notes/neoee_host.md` 9). The lobby hands them to libpng and keeps each pixel
//! as
//! `0xAARRGGBB`; this decoder is written from the published PNG and DEFLATE formats.
//!
//! What the install ships is decoded: 8-bit samples, not interlaced, of colour type 2 (RGB),
//! 3 (a palette, with `tRNS` alpha) or 6 (RGBA); anything else is [`PngError::Unsupported`].
//! Ancillary chunks (`gAMA`, `cHRM`, `pHYs`, `tEXt`, `tIME`) are skipped, as the lobby's loader
//! asks libpng for no gamma correction.
//!
//! No allocation: the caller gives a buffer for the inflated rows ([`inflated_bytes`]) and one
//! for the pixels.

use crate::index;

/// The longest side accepted.
pub const SIDE_MAX: u32 = 4096;
/// Bits in the length and distance tables' codes, at most.
const CODE_BITS_MAX: u32 = 15;
/// The literal/length and distance alphabets' sizes.
const LITERALS: u32 = 288;
const DISTANCES: u32 = 32;
const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
const _: () = assert!(LITERALS > 256, "the literals, the end and the lengths");
const _: () = assert!(DISTANCES == 32, "30 distance codes and two unused");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PngError {
    /// The file ends inside a chunk or the compressed stream.
    Truncated,
    /// Not a PNG, or a stream DEFLATE cannot decode.
    Corrupt,
    /// A kind of PNG the install does not use.
    Unsupported,
    /// A buffer the caller gave is too small.
    Buffer,
}

/// A PNG's header: its size and colour type (2, 3 or 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub width: u32,
    pub height: u32,
    pub colour_type: u8,
}

impl Header {
    /// Bytes a pixel takes in the inflated rows.
    fn bytes_per_pixel(&self) -> u32 {
        let bytes = match self.colour_type {
            2 => 3,
            3 => 1,
            _ => 4,
        };
        assert!(matches!(self.colour_type, 2 | 3 | 6), "a supported colour type");
        assert!(bytes >= 1, "a pixel has bytes");
        bytes
    }
}

/// The chunks of a PNG, in order: each one's type and data.
struct Chunks<'a> {
    bytes: &'a [u8],
    at: u32,
}

impl<'a> Iterator for Chunks<'a> {
    type Item = Result<([u8; 4], &'a [u8]), PngError>;

    fn next(&mut self) -> Option<Self::Item> {
        let length = u32::try_from(self.bytes.len()).ok()?;
        if self.at >= length {
            return None;
        }
        let Some(head) = self.bytes.get(index(self.at)..index(self.at) + 8) else {
            return Some(Err(PngError::Truncated));
        };
        let size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        let kind = [head[4], head[5], head[6], head[7]];
        let start = self.at + 8;
        let Some(end) = start.checked_add(size).filter(|e| e.saturating_add(4) <= length) else {
            return Some(Err(PngError::Truncated));
        };
        self.at = end + 4;
        assert!(self.at <= length, "the chunk's CRC is inside the file");
        assert!(end >= start, "a chunk's data runs forward");
        Some(Ok((kind, &self.bytes[index(start)..index(end)])))
    }
}

fn chunks(bytes: &[u8]) -> Result<Chunks<'_>, PngError> {
    if bytes.len() < 8 || bytes[..8] != SIGNATURE {
        return Err(PngError::Corrupt);
    }
    if u32::try_from(bytes.len()).is_err() {
        return Err(PngError::Unsupported);
    }
    assert!(bytes.len() >= 8, "past the signature");
    assert!(bytes[..8] == SIGNATURE, "a PNG's signature");
    Ok(Chunks { bytes, at: 8 })
}

/// Reads the header (`IHDR`).
pub fn header(bytes: &[u8]) -> Result<Header, PngError> {
    let (kind, data) = chunks(bytes)?.next().ok_or(PngError::Truncated)??;
    if kind != *b"IHDR" || data.len() != 13 {
        return Err(PngError::Corrupt);
    }
    let width = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
    let height = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
    let (depth, colour_type, method, filter, interlace) =
        (data[8], data[9], data[10], data[11], data[12]);
    let sized = (1..=SIDE_MAX).contains(&width) && (1..=SIDE_MAX).contains(&height);
    if !sized || depth != 8 || !matches!(colour_type, 2 | 3 | 6) {
        return Err(PngError::Unsupported);
    }
    if method != 0 || filter != 0 || interlace != 0 {
        return Err(PngError::Unsupported);
    }
    assert!(width >= 1 && height >= 1, "a picture has pixels");
    assert!(width <= SIDE_MAX && height <= SIDE_MAX, "bounded sides");
    Ok(Header { width, height, colour_type })
}

/// The bytes the inflated rows of a PNG with `header` take: each row its filter byte and its
/// pixels.
pub fn inflated_bytes(header: &Header) -> u32 {
    let row = header.width * header.bytes_per_pixel() + 1;
    let bytes = row * header.height;
    assert!(row >= 2, "a filter byte and a pixel");
    assert!(bytes >= row, "a row at least");
    bytes
}

/// Decodes a PNG into `pixels` (`0xAARRGGBB`, top row first, `width × height` of them),
/// inflating into `inflated` ([`inflated_bytes`] at least).
pub fn decode(bytes: &[u8], inflated: &mut [u8], pixels: &mut [u32]) -> Result<Header, PngError> {
    let header = header(bytes)?;
    let size = inflated_bytes(&header);
    let count = header.width * header.height;
    if inflated.len() < index(size) || pixels.len() < index(count) {
        return Err(PngError::Buffer);
    }
    let mut palette = [0xff00_0000u32; 256];
    let mut stream = Stream::new(bytes);
    for chunk in chunks(bytes)? {
        let (kind, data) = chunk?;
        match &kind {
            b"PLTE" => read_palette(data, &mut palette)?,
            b"tRNS" if header.colour_type == 3 => {
                for (entry, &alpha) in palette.iter_mut().zip(data) {
                    *entry = (*entry & 0x00ff_ffff) | (u32::from(alpha) << 24);
                }
            }
            b"IEND" => break,
            _ => {}
        }
    }
    stream.skip_zlib_header()?;
    let written = inflate(&mut stream, &mut inflated[..index(size)])?;
    if written != size {
        return Err(PngError::Truncated);
    }
    unfilter(&header, &mut inflated[..index(size)])?;
    expand(&header, &inflated[..index(size)], &palette, &mut pixels[..index(count)]);
    assert!(written == size, "every row inflated");
    Ok(header)
}

fn read_palette(data: &[u8], palette: &mut [u32; 256]) -> Result<(), PngError> {
    if data.len() % 3 != 0 || data.len() > 3 * 256 {
        return Err(PngError::Corrupt);
    }
    for (entry, rgb) in palette.iter_mut().zip(data.chunks_exact(3)) {
        let colour = (u32::from(rgb[0]) << 16) | (u32::from(rgb[1]) << 8) | u32::from(rgb[2]);
        *entry = 0xff00_0000 | colour;
    }
    assert!(palette.len() == 256, "a byte's entries");
    Ok(())
}

/// The concatenated `IDAT` data read bit by bit, least significant bit first.
struct Stream<'a> {
    bytes: &'a [u8],
    /// The next chunk to look at, and the current `IDAT`'s data and position in it.
    chunk_at: u32,
    data: &'a [u8],
    at: u32,
    bits: u32,
    count: u32,
}

impl<'a> Stream<'a> {
    fn new(bytes: &'a [u8]) -> Stream<'a> {
        assert!(bytes.len() >= 8, "a signature was checked");
        Stream { bytes, chunk_at: 8, data: &[], at: 0, bits: 0, count: 0 }
    }

    /// The next byte of the image data, from the next `IDAT` when this one is used up.
    fn byte(&mut self) -> Result<u8, PngError> {
        let chunk_count_max = self.bytes.len();
        for _ in 0..chunk_count_max {
            if let Some(&byte) = self.data.get(index(self.at)) {
                self.at += 1;
                return Ok(byte);
            }
            let mut rest = Chunks { bytes: self.bytes, at: self.chunk_at };
            let (kind, data) = rest.next().ok_or(PngError::Truncated)??;
            self.chunk_at = rest.at;
            if kind == *b"IEND" {
                return Err(PngError::Truncated);
            }
            if kind == *b"IDAT" {
                self.data = data;
                self.at = 0;
            }
        }
        Err(PngError::Truncated)
    }

    fn skip_zlib_header(&mut self) -> Result<(), PngError> {
        let (method, flags) = (self.byte()?, self.byte()?);
        let check = (u32::from(method) << 8) | u32::from(flags);
        assert!(check <= 0xffff, "two bytes");
        if method & 0x0f != 8 || check % 31 != 0 || flags & 0x20 != 0 {
            return Err(PngError::Corrupt);
        }
        assert!(self.count == 0, "byte aligned");
        Ok(())
    }

    fn bits(&mut self, wanted: u32) -> Result<u32, PngError> {
        assert!(wanted <= 16, "at most two bytes at once");
        while self.count < wanted {
            self.bits |= u32::from(self.byte()?) << self.count;
            self.count += 8;
        }
        let value = self.bits & ((1u32 << wanted) - 1);
        self.bits >>= wanted;
        self.count -= wanted;
        assert!(value < 1 << wanted, "no more bits than asked");
        assert!(self.count < 32, "a word of bits at most");
        Ok(value)
    }

    fn align(&mut self) {
        let drop = self.count % 8;
        self.bits >>= drop;
        self.count -= drop;
        assert!(self.count % 8 == 0, "whole bytes left");
    }
}

/// A canonical Huffman code: the count of codes of each length and the symbols in code order.
struct Huffman {
    counts: [u16; 16],
    symbols: [u16; LITERALS as usize],
}

impl Huffman {
    fn new(lengths: &[u8]) -> Result<Huffman, PngError> {
        assert!(lengths.len() <= LITERALS as usize, "an alphabet's lengths");
        let mut code = Huffman { counts: [0; 16], symbols: [0; LITERALS as usize] };
        for &length in lengths {
            code.counts[usize::from(length)] += 1;
        }
        code.counts[0] = 0;
        let mut offsets = [0u16; 16];
        for length in 1..16 {
            offsets[length] = offsets[length - 1] + code.counts[length - 1];
        }
        for (symbol, &length) in lengths.iter().enumerate() {
            if length != 0 {
                let slot = &mut offsets[usize::from(length)];
                code.symbols[usize::from(*slot)] = u16::try_from(symbol).expect("a small symbol");
                *slot += 1;
            }
        }
        assert!(code.counts.iter().map(|&c| usize::from(c)).sum::<usize>() <= lengths.len());
        let mut left = 1i32;
        for length in 1..16 {
            left = (left << 1) - i32::from(code.counts[length]);
            if left < 0 {
                return Err(PngError::Corrupt);
            }
        }
        assert!(left >= 0, "not over-subscribed");
        Ok(code)
    }

    fn decode(&self, stream: &mut Stream<'_>) -> Result<u16, PngError> {
        assert!(self.counts[0] == 0, "no codes of length zero");
        let (mut code, mut first, mut index_at) = (0i32, 0i32, 0i32);
        for length in 1..=CODE_BITS_MAX {
            code |= i32::try_from(stream.bits(1)?).expect("a bit");
            let count = i32::from(self.counts[index(length)]);
            if code - count < first {
                let at = usize::try_from(index_at + (code - first)).expect("in the table");
                return Ok(self.symbols[at]);
            }
            index_at += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(PngError::Corrupt)
    }
}

const LENGTH_BASES: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] =
    [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DISTANCE_BASES: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DISTANCE_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
/// The order the code-length code's lengths come in.
const CODE_LENGTH_ORDER: [u8; 19] =
    [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/// Inflates a DEFLATE stream into `target`, which it must fill exactly; returns the bytes
/// written.
fn inflate(stream: &mut Stream<'_>, target: &mut [u8]) -> Result<u32, PngError> {
    let size = u32::try_from(target.len()).map_err(|_| PngError::Buffer)?;
    assert!(stream.count <= 32, "a bit buffer");
    let mut written = 0u32;
    // Each block writes at least one byte or ends the stream; an empty stored block writes
    // none, so the bound allows one per byte and one more for each.
    for _ in 0..=u64::from(size) * 2 + 1 {
        let last = stream.bits(1)? == 1;
        match stream.bits(2)? {
            0 => written = stored(stream, target, written)?,
            1 => written = fixed(stream, target, written)?,
            2 => written = dynamic(stream, target, written)?,
            _ => return Err(PngError::Corrupt),
        }
        if last {
            assert!(written <= size, "inside the target");
            return Ok(written);
        }
    }
    Err(PngError::Corrupt)
}

fn stored(stream: &mut Stream<'_>, target: &mut [u8], written: u32) -> Result<u32, PngError> {
    stream.align();
    let length = stream.bits(16)?;
    let complement = stream.bits(16)?;
    if length != !complement & 0xffff {
        return Err(PngError::Corrupt);
    }
    let end = written + length;
    if index(end) > target.len() {
        return Err(PngError::Buffer);
    }
    assert!(stream.count % 8 == 0, "a stored block starts on a byte");
    for slot in &mut target[index(written)..index(end)] {
        *slot = u8::try_from(stream.bits(8)?).expect("a byte");
    }
    assert!(end >= written, "a stored block adds bytes");
    Ok(end)
}

fn fixed(stream: &mut Stream<'_>, target: &mut [u8], written: u32) -> Result<u32, PngError> {
    let mut lengths = [0u8; LITERALS as usize];
    for (symbol, length) in lengths.iter_mut().enumerate() {
        *length = match symbol {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    assert_eq!(lengths[256], 7, "the end code is seven bits");
    assert_eq!(lengths[0], 8, "literals from eight");
    let literals = Huffman::new(&lengths)?;
    let distances = Huffman::new(&[5u8; 30])?;
    codes(stream, &literals, &distances, target, written)
}

fn dynamic(stream: &mut Stream<'_>, target: &mut [u8], written: u32) -> Result<u32, PngError> {
    let literal_count = stream.bits(5)? + 257;
    let distance_count = stream.bits(5)? + 1;
    let code_count = stream.bits(4)? + 4;
    if literal_count > 286 || distance_count > 30 {
        return Err(PngError::Corrupt);
    }
    let mut code_lengths = [0u8; 19];
    for &at in &CODE_LENGTH_ORDER[..index(code_count)] {
        code_lengths[usize::from(at)] = u8::try_from(stream.bits(3)?).expect("three bits");
    }
    let code = Huffman::new(&code_lengths)?;
    let total = index(literal_count + distance_count);
    let mut lengths = [0u8; LITERALS as usize + DISTANCES as usize];
    let mut at = 0usize;
    while at < total {
        let symbol = code.decode(stream)?;
        let (value, repeat) = match symbol {
            0..=15 => (u8::try_from(symbol).expect("a length"), 1),
            16 if at > 0 => (lengths[at - 1], 3 + stream.bits(2)?),
            17 => (0, 3 + stream.bits(3)?),
            18 => (0, 11 + stream.bits(7)?),
            _ => return Err(PngError::Corrupt),
        };
        if at + index(repeat) > total {
            return Err(PngError::Corrupt);
        }
        lengths[at..at + index(repeat)].fill(value);
        at += index(repeat);
    }
    assert_eq!(at, total, "every length read");
    let split = index(literal_count);
    assert!(split >= 257 && split <= total, "the literals, then the distances");
    let literals = Huffman::new(&lengths[..split])?;
    let distances = Huffman::new(&lengths[split..total])?;
    codes(stream, &literals, &distances, target, written)
}

fn codes(
    stream: &mut Stream<'_>,
    literals: &Huffman,
    distances: &Huffman,
    target: &mut [u8],
    mut written: u32,
) -> Result<u32, PngError> {
    let size = u32::try_from(target.len()).map_err(|_| PngError::Buffer)?;
    // Every symbol but the end writes a byte or more.
    for _ in 0..=size - written.min(size) + 1 {
        let symbol = literals.decode(stream)?;
        if symbol < 256 {
            if written >= size {
                return Err(PngError::Buffer);
            }
            target[index(written)] = u8::try_from(symbol).expect("a literal");
            written += 1;
            continue;
        }
        if symbol == 256 {
            return Ok(written);
        }
        let code = usize::from(symbol - 257);
        let (Some(&base), Some(&extra)) = (LENGTH_BASES.get(code), LENGTH_EXTRA.get(code)) else {
            return Err(PngError::Corrupt);
        };
        let length = u32::from(base) + stream.bits(u32::from(extra))?;
        let code = usize::from(distances.decode(stream)?);
        let (Some(&base), Some(&extra)) = (DISTANCE_BASES.get(code), DISTANCE_EXTRA.get(code))
        else {
            return Err(PngError::Corrupt);
        };
        let distance = u32::from(base) + stream.bits(u32::from(extra))?;
        if distance > written || written + length > size {
            return Err(PngError::Corrupt);
        }
        assert!(distance >= 1 && length >= 3, "a back reference");
        for _ in 0..length {
            target[index(written)] = target[index(written - distance)];
            written += 1;
        }
    }
    Err(PngError::Corrupt)
}

/// Undoes each row's filter in place (filter types 0 to 4).
fn unfilter(header: &Header, rows: &mut [u8]) -> Result<(), PngError> {
    let pixel = index(header.bytes_per_pixel());
    let stride = index(header.width) * pixel + 1;
    assert_eq!(rows.len(), stride * index(header.height), "whole rows");
    assert!(pixel <= 4, "four bytes a pixel at most");
    for row in 0..index(header.height) {
        let (above, rest) = rows.split_at_mut(row * stride);
        let previous = if row == 0 { None } else { Some(&above[(row - 1) * stride + 1..]) };
        let current = &mut rest[..stride];
        let filter = current[0];
        let line = &mut current[1..];
        for x in 0..line.len() {
            let a = if x >= pixel { line[x - pixel] } else { 0 };
            let b = previous.map_or(0, |p| p[x]);
            let c = if x >= pixel { previous.map_or(0, |p| p[x - pixel]) } else { 0 };
            let add = match filter {
                0 => 0,
                1 => a,
                2 => b,
                3 => u8::try_from((u16::from(a) + u16::from(b)) / 2).expect("an average"),
                4 => paeth(a, b, c),
                _ => return Err(PngError::Corrupt),
            };
            line[x] = line[x].wrapping_add(add);
        }
    }
    Ok(())
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = i16::from(a) + i16::from(b) - i16::from(c);
    assert!((-255..=510).contains(&p), "a byte's estimate");
    let (pa, pb, pc) =
        ((p - i16::from(a)).abs(), (p - i16::from(b)).abs(), (p - i16::from(c)).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

fn expand(header: &Header, rows: &[u8], palette: &[u32; 256], pixels: &mut [u32]) {
    let pixel = index(header.bytes_per_pixel());
    let stride = index(header.width) * pixel + 1;
    assert_eq!(pixels.len(), index(header.width * header.height), "a pixel each");
    assert_eq!(rows.len(), stride * index(header.height), "whole rows");
    for (row, out) in rows.chunks_exact(stride).zip(pixels.chunks_exact_mut(index(header.width))) {
        for (source, target) in row[1..].chunks_exact(pixel).zip(out.iter_mut()) {
            *target = match header.colour_type {
                3 => palette[usize::from(source[0])],
                2 => argb(0xff, source[0], source[1], source[2]),
                _ => argb(source[3], source[0], source[1], source[2]),
            };
        }
    }
}

fn argb(a: u8, r: u8, g: u8, b: u8) -> u32 {
    let colour = (u32::from(a) << 24) | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
    assert_eq!(colour >> 24, u32::from(a), "alpha on top");
    colour
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2 by 2 RGBA picture written by hand: a zlib header, one stored block (rows filtered
    /// with types 0 and 1), and the CRCs left as zero, which the decoder does not read.
    fn stored_picture() -> [u8; 82] {
        let mut file = [0u8; 82];
        file[..8].copy_from_slice(&SIGNATURE);
        let ihdr = [0, 0, 0, 2, 0, 0, 0, 2, 8, 6, 0, 0, 0];
        file[8..12].copy_from_slice(&13u32.to_be_bytes());
        file[12..16].copy_from_slice(b"IHDR");
        file[16..29].copy_from_slice(&ihdr);
        // CRC at 29..33. The IDAT: 2 + 5 + 18 bytes.
        file[33..37].copy_from_slice(&25u32.to_be_bytes());
        file[37..41].copy_from_slice(b"IDAT");
        let rows = [0, 1, 2, 3, 4, 5, 6, 7, 8, 1, 10, 20, 30, 40, 1, 1, 1, 1];
        file[41..43].copy_from_slice(&[0x78, 0x01]);
        file[43] = 1;
        file[44..46].copy_from_slice(&18u16.to_le_bytes());
        file[46..48].copy_from_slice(&(!18u16).to_le_bytes());
        file[48..66].copy_from_slice(&rows);
        // CRC at 66..70, then IEND.
        file[70..74].copy_from_slice(&0u32.to_be_bytes());
        file[74..78].copy_from_slice(b"IEND");
        file
    }

    #[test]
    fn a_stored_picture_decodes_with_its_filters() {
        // Checks a stored block and the Sub filter: the second row's second pixel adds the first.
        let file = stored_picture();
        let mut inflated = [0u8; 18];
        let mut pixels = [0u32; 4];
        let header = decode(&file, &mut inflated, &mut pixels).expect("decodes");
        assert_eq!((header.width, header.height, header.colour_type), (2, 2, 6));
        assert_eq!(pixels[0], 0x0401_0203);
        assert_eq!(pixels[1], 0x0805_0607);
        assert_eq!(pixels[2], 0x280a_141e);
        assert_eq!(pixels[3], 0x290b_151f);
    }

    #[test]
    fn small_buffers_and_bad_files_are_refused() {
        // Checks the errors: a short pixel buffer, a broken signature, a truncated file.
        let file = stored_picture();
        let mut inflated = [0u8; 18];
        let mut pixels = [0u32; 3];
        assert_eq!(decode(&file, &mut inflated, &mut pixels), Err(PngError::Buffer));
        let mut broken = file;
        broken[1] = b'Q';
        assert_eq!(header(&broken), Err(PngError::Corrupt));
        assert_eq!(header(&file[..20]), Err(PngError::Truncated));
    }

    #[test]
    fn paeth_picks_the_nearest_neighbour() {
        // Checks the predictor against the specification's tie order: a, then b, then c.
        assert_eq!(paeth(10, 20, 10), 20);
        assert_eq!(paeth(20, 10, 10), 20);
        assert_eq!(paeth(5, 5, 5), 5);
        assert_eq!(paeth(100, 0, 200), 0);
    }
}
