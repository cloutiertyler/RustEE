//! PKWARE Data Compression Library "explode": the decompressor for packed `.ssa` entries.
//!
//! The format, as documented by Mark Adler's `blast.c`:
//!
//! - Two header bytes: literal coding (0 = raw bytes, 1 = Huffman-coded "ASCII" mode) and the
//!   dictionary size as a number of low distance bits (4, 5 or 6: 1, 2 or 4 KiB).
//! - Then a bit stream, least significant bit first. Each item starts with one bit: 0 is a
//!   literal (8 raw bits in binary mode); 1 is a back-reference: a Huffman-coded length symbol
//!   with extra bits, then a Huffman-coded distance symbol whose value is shifted up by 2 bits
//!   (for length 2) or by the dictionary bits, plus that many raw bits, plus one.
//! - Length 519 ends the stream.
//! - Huffman codes are canonical but stored with every bit inverted.
//!
//! Empire Earth only uses binary mode with a 4 KiB dictionary, and ASCII mode is reported as
//! unsupported rather than guessed at.

/// Code lengths of the 16 length symbols, expanded from `blast.c`'s run-length table.
pub const LENGTH_CODE_LENGTHS: [u8; 16] = [2, 3, 3, 3, 4, 4, 4, 5, 5, 5, 5, 6, 6, 6, 7, 7];
/// Code lengths of the 64 distance symbols.
pub const DISTANCE_CODE_LENGTHS: [u8; 64] = [
    2, 4, 4, 5, 5, 5, 5, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7,
    7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8,
];
/// Length symbol -> base length and extra bits.
pub const LENGTH_BASE: [u32; 16] = [3, 2, 4, 5, 6, 7, 8, 9, 10, 12, 16, 24, 40, 72, 136, 264];
pub const LENGTH_EXTRA_BITS: [u32; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8];
/// The length that ends the stream: base 264 plus 8 extra bits of all ones.
pub const END_LENGTH: u32 = 519;
const CODE_BITS_MAX: u32 = 13;

const _: () = assert!(LENGTH_BASE[15] + (1 << LENGTH_EXTRA_BITS[15]) - 1 == END_LENGTH);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The stream ran out before its end code.
    Truncated,
    /// ASCII-mode literals; Empire Earth never uses them.
    UnsupportedLiteralMode,
    BadDictionarySize,
    BadCode,
    /// A back-reference before the start of the output.
    DistanceTooFar,
    /// More output than the caller's buffer holds.
    Overflow,
    /// The stream ended after a different number of bytes than the archive declared.
    WrongLength,
}

/// A canonical Huffman decoding table: how many codes of each length, and the symbols in
/// canonical order.
#[derive(Clone, Copy, Debug)]
pub struct Huffman<const SYMBOLS: usize> {
    count: [u16; CODE_BITS_MAX as usize + 1],
    symbol: [u16; SYMBOLS],
}

impl<const SYMBOLS: usize> Huffman<SYMBOLS> {
    pub fn new(lengths: &[u8; SYMBOLS]) -> Self {
        let mut huffman = Huffman { count: [0; CODE_BITS_MAX as usize + 1], symbol: [0; SYMBOLS] };
        for length in lengths {
            assert!(u32::from(*length) <= CODE_BITS_MAX && *length > 0);
            huffman.count[usize::from(*length)] += 1;
        }
        let mut offsets = [0u16; CODE_BITS_MAX as usize + 2];
        for length in 1..=CODE_BITS_MAX as usize {
            offsets[length + 1] = offsets[length] + huffman.count[length];
        }
        for (symbol, length) in (0u16..).zip(lengths) {
            let slot = &mut offsets[usize::from(*length)];
            huffman.symbol[usize::from(*slot)] = symbol;
            *slot += 1;
        }
        assert_eq!(usize::from(offsets[CODE_BITS_MAX as usize + 1]), SYMBOLS);
        huffman
    }

    fn decode(&self, bits: &mut Bits<'_>) -> Result<u32, Error> {
        assert!(self.count[0] == 0, "no symbol has a zero-length code");
        let (mut code, mut first, mut index): (u32, u32, u32) = (0, 0, 0);
        for length in 1..=CODE_BITS_MAX as usize {
            // Codes are stored inverted, most significant bit first.
            code |= bits.bit()? ^ 1;
            let count = u32::from(self.count[length]);
            if code < first + count {
                let position = usize::try_from(index + code - first).expect("small");
                assert!(position < SYMBOLS, "the code tables are complete");
                return Ok(u32::from(self.symbol[position]));
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(Error::BadCode)
    }
}

/// Reads bits least significant first.
#[derive(Debug)]
struct Bits<'a> {
    input: &'a [u8],
    position: usize,
    buffer: u32,
    available: u32,
}

impl Bits<'_> {
    fn bit(&mut self) -> Result<u32, Error> {
        assert!(self.available < 24);
        let bit = self.bits(1)?;
        assert!(bit <= 1);
        Ok(bit)
    }

    fn bits(&mut self, count: u32) -> Result<u32, Error> {
        assert!(count <= 16);
        while self.available < count {
            let byte = *self.input.get(self.position).ok_or(Error::Truncated)?;
            self.buffer |= u32::from(byte) << self.available;
            self.available += 8;
            self.position += 1;
        }
        let value = self.buffer & ((1u32 << count) - 1);
        self.buffer >>= count;
        self.available -= count;
        assert!(self.available < 24);
        Ok(value)
    }
}

/// Explodes a DCL stream into `output`, returning the number of bytes written.
pub fn explode(input: &[u8], output: &mut [u8]) -> Result<u32, Error> {
    assert!(u32::try_from(output.len()).is_ok(), "outputs are bounded by archives");
    let lengths = Huffman::new(&LENGTH_CODE_LENGTHS);
    let distances = Huffman::new(&DISTANCE_CODE_LENGTHS);
    let mut bits = Bits { input, position: 0, buffer: 0, available: 0 };
    match bits.bits(8)? {
        0 => {}
        1 => return Err(Error::UnsupportedLiteralMode),
        _ => return Err(Error::BadDictionarySize),
    }
    let dictionary_bits = bits.bits(8)?;
    if !(4..=6).contains(&dictionary_bits) {
        return Err(Error::BadDictionarySize);
    }
    let mut written: usize = 0;
    // Every item writes at least one byte or ends the stream, so this bounds the loop.
    for _ in 0..=output.len() {
        if bits.bit()? == 0 {
            let literal = bits.bits(8)?;
            *output.get_mut(written).ok_or(Error::Overflow)? =
                u8::try_from(literal).expect("8 bits");
            written += 1;
            continue;
        }
        let symbol = usize::try_from(lengths.decode(&mut bits)?).expect("small");
        let length = LENGTH_BASE[symbol] + bits.bits(LENGTH_EXTRA_BITS[symbol])?;
        if length == END_LENGTH {
            assert!(written <= output.len());
            return Ok(u32::try_from(written).expect("output is bounded by the archive"));
        }
        let shift = if length == 2 { 2 } else { dictionary_bits };
        let distance = (distances.decode(&mut bits)? << shift) + bits.bits(shift)? + 1;
        copy_back(output, &mut written, usize::try_from(distance).expect("small"), length)?;
    }
    Err(Error::Overflow)
}

/// Copies `length` bytes from `distance` back, byte by byte, so a copy may overlap itself.
fn copy_back(
    output: &mut [u8],
    written: &mut usize,
    distance: usize,
    length: u32,
) -> Result<(), Error> {
    assert!(*written <= output.len());
    if distance > *written {
        return Err(Error::DistanceTooFar);
    }
    let length = usize::try_from(length).expect("small");
    if *written + length > output.len() {
        return Err(Error::Overflow);
    }
    for _ in 0..length {
        output[*written] = output[*written - distance];
        *written += 1;
    }
    assert!(*written <= output.len());
    Ok(())
}

/// The dictionary bits this compressor writes: 6, a 4 KiB window, the size Empire Earth's files
/// use.
pub const IMPLODE_DICTIONARY_BITS: u32 = 6;
/// The window a back-reference may reach (lengths over 2), and the shortest and longest match
/// it writes.
const WINDOW_BYTES: usize = 1 << (IMPLODE_DICTIONARY_BITS + 6);
const MATCH_MIN: usize = 3;
const MATCH_MAX: usize = END_LENGTH as usize - 1;
/// How many earlier positions a match search tries, bounding the work per byte.
const CHAIN_MAX: u32 = 64;
const HASH_BITS: u32 = 12;

/// Writes bits least significant first, the order [`explode`] reads them.
struct BitWriter<'a> {
    output: &'a mut [u8],
    position: usize,
    buffer: u32,
    count: u32,
}

impl BitWriter<'_> {
    fn bits(&mut self, value: u32, count: u32) -> Result<(), Error> {
        assert!(count <= 16, "at most 16 bits at once");
        assert!(count == 32 || value >> count == 0, "the value fits its bits");
        self.buffer |= value << self.count;
        self.count += count;
        while self.count >= 8 {
            *self.output.get_mut(self.position).ok_or(Error::Overflow)? =
                self.buffer.to_le_bytes()[0];
            self.position += 1;
            self.buffer >>= 8;
            self.count -= 8;
        }
        assert!(self.count < 8, "whole bytes are flushed");
        Ok(())
    }

    /// A canonical code of `length` bits, most significant first, every bit inverted, as
    /// [`Huffman::decode`] reads it.
    fn code(&mut self, code: u32, length: u32) -> Result<(), Error> {
        assert!((1..=CODE_BITS_MAX).contains(&length), "a code length");
        assert!(code >> length == 0, "the code fits its length");
        for bit in (0..length).rev() {
            self.bits(((code >> bit) & 1) ^ 1, 1)?;
        }
        Ok(())
    }

    fn finish(mut self) -> Result<usize, Error> {
        if self.count > 0 {
            *self.output.get_mut(self.position).ok_or(Error::Overflow)? =
                self.buffer.to_le_bytes()[0];
            self.position += 1;
        }
        assert!(self.position <= self.output.len(), "inside the output");
        assert!(self.count < 8, "less than a byte was left");
        Ok(self.position)
    }
}

/// The canonical codes for `lengths`, in the order [`Huffman::new`] assigns them: by length,
/// then by symbol.
fn canonical<const SYMBOLS: usize>(lengths: &[u8; SYMBOLS]) -> [u16; SYMBOLS] {
    let mut codes = [0u16; SYMBOLS];
    let mut next = 0u32;
    for length in 1..=CODE_BITS_MAX {
        for (symbol, l) in lengths.iter().enumerate() {
            if u32::from(*l) == length {
                codes[symbol] = u16::try_from(next).expect("codes fit 13 bits");
                next += 1;
            }
        }
        next <<= 1;
    }
    assert_eq!(next, 1 << (CODE_BITS_MAX + 1), "a complete code fills every length");
    assert!(lengths.iter().all(|l| *l > 0), "every symbol has a code");
    codes
}

/// The length symbol whose range holds `length` (2 to 519).
fn length_symbol(length: u32) -> usize {
    let symbol = (0..16)
        .find(|s| {
            LENGTH_BASE[*s] <= length && length < LENGTH_BASE[*s] + (1 << LENGTH_EXTRA_BITS[*s])
        })
        .expect("lengths 2 to 519 have a symbol");
    assert!(length >= LENGTH_BASE[symbol], "at or past the base");
    assert!(length - LENGTH_BASE[symbol] < 1 << LENGTH_EXTRA_BITS[symbol], "in the extra bits");
    symbol
}

/// The hash of the three bytes at `at`.
fn hash3(input: &[u8], at: usize) -> usize {
    let value =
        u32::from(input[at]) << 16 | u32::from(input[at + 1]) << 8 | u32::from(input[at + 2]);
    let hash = (value.wrapping_mul(2_654_435_761) >> (32 - HASH_BITS)) as usize;
    assert!(hash < 1 << HASH_BITS, "a bucket");
    assert!(at + 2 < input.len(), "three bytes");
    hash
}

/// The longest match for the bytes at `at` among the earlier positions in its chain, within
/// the window: (length, distance), or none shorter than three bytes.
fn longest_match(
    input: &[u8],
    at: usize,
    head: &[u32; 1 << HASH_BITS],
    previous: &[u32; WINDOW_BYTES],
) -> Option<(usize, usize)> {
    if at + MATCH_MIN > input.len() {
        return None;
    }
    let limit = (input.len() - at).min(MATCH_MAX);
    let mut candidate = head[hash3(input, at)];
    let mut best: Option<(usize, usize)> = None;
    for _ in 0..CHAIN_MAX {
        let Some(from) = candidate.checked_sub(1).map(|c| c as usize) else { break };
        if from >= at || at - from > WINDOW_BYTES {
            break;
        }
        let length = (0..limit).take_while(|k| input[from + k] == input[at + k]).count();
        if length >= MATCH_MIN && best.is_none_or(|(l, _)| length > l) {
            best = Some((length, at - from));
        }
        candidate = previous[from % WINDOW_BYTES];
    }
    assert!(best.is_none_or(|(l, d)| l >= MATCH_MIN && d >= 1), "a real match");
    assert!(best.is_none_or(|(l, d)| l <= limit && d <= WINDOW_BYTES), "within bounds");
    best
}

/// Implodes `input` into `output` as a DCL stream in binary mode with a 4 KiB dictionary,
/// which [`explode`] reads back; returns the bytes written. Matches are found greedily through
/// a hash chain over the window, so the stream is valid and compact, though not necessarily
/// the original encoder's bytes.
pub fn implode(input: &[u8], output: &mut [u8]) -> Result<u32, Error> {
    let lengths = canonical(&LENGTH_CODE_LENGTHS);
    let distances = canonical(&DISTANCE_CODE_LENGTHS);
    let output_bytes = output.len();
    let mut writer = BitWriter { output, position: 0, buffer: 0, count: 0 };
    writer.bits(0, 8)?;
    writer.bits(IMPLODE_DICTIONARY_BITS, 8)?;
    let mut head = [0u32; 1 << HASH_BITS];
    let mut previous = [0u32; WINDOW_BYTES];
    let mut at = 0usize;
    // Each pass writes at least one byte of input.
    for _ in 0..=input.len() {
        if at >= input.len() {
            break;
        }
        let found = longest_match(input, at, &head, &previous);
        let step = found.map_or(1, |(length, _)| length);
        match found {
            None => {
                writer.bits(0, 1)?;
                writer.bits(u32::from(input[at]), 8)?;
            }
            Some((length, distance)) => {
                let length = u32::try_from(length).expect("under 519");
                let symbol = length_symbol(length);
                writer.bits(1, 1)?;
                writer.code(u32::from(lengths[symbol]), u32::from(LENGTH_CODE_LENGTHS[symbol]))?;
                writer.bits(length - LENGTH_BASE[symbol], LENGTH_EXTRA_BITS[symbol])?;
                let back = u32::try_from(distance - 1).expect("within the window");
                let high = usize::try_from(back >> IMPLODE_DICTIONARY_BITS).expect("small");
                writer.code(u32::from(distances[high]), u32::from(DISTANCE_CODE_LENGTHS[high]))?;
                writer
                    .bits(back & ((1 << IMPLODE_DICTIONARY_BITS) - 1), IMPLODE_DICTIONARY_BITS)?;
            }
        }
        for position in at..at + step {
            if position + MATCH_MIN <= input.len() {
                let bucket = hash3(input, position);
                previous[position % WINDOW_BYTES] = head[bucket];
                head[bucket] = u32::try_from(position + 1).expect("inputs under 4 GiB");
            }
        }
        at += step;
    }
    let end = length_symbol(END_LENGTH);
    writer.bits(1, 1)?;
    writer.code(u32::from(lengths[end]), u32::from(LENGTH_CODE_LENGTHS[end]))?;
    writer.bits(END_LENGTH - LENGTH_BASE[end], LENGTH_EXTRA_BITS[end])?;
    let written = writer.finish()?;
    assert_eq!(at, input.len(), "every input byte is coded");
    assert!(written >= 2, "the header at least");
    assert!(written <= output_bytes, "inside the output");
    Ok(u32::try_from(written).expect("bounded by the output"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_complete_prefix_codes() {
        // Kraft equality: a complete code's 2^-length sum is exactly one.
        let kraft =
            |lengths: &[u8]| lengths.iter().map(|l| 1u32 << (13 - u32::from(*l))).sum::<u32>();
        assert_eq!(kraft(&LENGTH_CODE_LENGTHS), 1 << 13);
        assert_eq!(kraft(&DISTANCE_CODE_LENGTHS), 1 << 13);
    }

    #[test]
    fn rejects_bad_headers() {
        let mut output = [0u8; 8];
        assert_eq!(explode(&[], &mut output), Err(Error::Truncated));
        assert_eq!(explode(&[1, 6], &mut output), Err(Error::UnsupportedLiteralMode));
        assert_eq!(explode(&[0, 9], &mut output), Err(Error::BadDictionarySize));
    }

    /// Imploded data explodes back to itself: empty, short, repetitive (long overlapping
    /// matches), and varied input spanning more than the window; repetitive data shrinks.
    #[test]
    fn implode_round_trips_through_explode() {
        let mut varied = [0u8; 9000];
        let mut state = 1u32;
        for byte in &mut varied {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            *byte = (state >> 24) as u8 % 7 + b'a';
        }
        let inputs: [&[u8]; 4] = [b"", b"ab", &[b'x'; 3000], &varied];
        let mut packed = [0u8; 12_000];
        let mut unpacked = [0u8; 9000];
        for input in inputs {
            let size = implode(input, &mut packed).unwrap() as usize;
            let back = explode(&packed[..size], &mut unpacked).unwrap() as usize;
            assert_eq!(&unpacked[..back], input, "round trip of {} bytes", input.len());
        }
        let size = implode(&[b'x'; 3000], &mut packed).unwrap();
        assert!(size < 100, "a long run packs to a few bytes, got {size}");
        assert_eq!(implode(&varied, &mut packed[..10]), Err(Error::Overflow));
    }
}
