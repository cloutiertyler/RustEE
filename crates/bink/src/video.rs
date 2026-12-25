//! The video codec (revisions `c` to `i`): each frame codes a luma plane and two half-size
//! chroma planes in eight-by-eight blocks.
//!
//! A plane begins with nine *bundles*, streams of values that the blocks draw from in order:
//! the block types, the types inside scaled blocks, colours, two-colour patterns, motion
//! offsets across and down, the intra and inter blocks' DC values, and run lengths. Each bundle
//! states its code tree up front; its values then arrive in batches, one batch a block row at
//! most, read at the start of a row whenever the bundle has nothing left over. A batch is a
//! count of `length` bits (the width the plane's size gives the bundle; 0 ends the bundle for
//! the plane), then the values: Huffman-coded through the bundle's tree, or one value repeated
//! when a flag says so. Colours code their high nibble through one of sixteen further trees,
//! picked by the previous colour's high nibble. DC values are deltas in groups of eight.
//!
//! The blocks of a row then take their type and draw on the bundles (`video::blocks`). A
//! plane's data ends on a 32-bit boundary. Inter blocks copy from the previous frame, so the
//! decoder keeps two pictures and swaps them each frame.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "bundle values are bit fields of known width, and plane offsets fit the planes"
)]

pub mod blocks;

use crate::bits::Bits;
use crate::tables::{BLOCK_RUNS, TREE_CODES, TREE_LENGTHS};
use crate::{Error, HEIGHT_MAX, WIDTH_MAX};

/// Bits a DC value's first value has (less one for the inter blocks' sign).
const DC_START_BITS: u32 = 11;

/// The bundles, in the order a row reads them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    BlockTypes = 0,
    SubBlockTypes,
    Colors,
    Pattern,
    XOffset,
    YOffset,
    IntraDc,
    InterDc,
    Run,
}

const SOURCES: [Source; 9] = [
    Source::BlockTypes,
    Source::SubBlockTypes,
    Source::Colors,
    Source::Pattern,
    Source::XOffset,
    Source::YOffset,
    Source::IntraDc,
    Source::InterDc,
    Source::Run,
];

/// Each tree's decoding table: indexed by the next seven bits, the code's length in the high
/// nibble and its symbol in the low. Built at compile time from the codes.
static LOOKUP: [[u8; 128]; 16] = {
    let mut lookup = [[0u8; 128]; 16];
    let mut tree = 0;
    while tree < 16 {
        let mut symbol = 0;
        while symbol < 16 {
            let length = TREE_LENGTHS[tree][symbol];
            let code = TREE_CODES[tree][symbol] as usize;
            let mut high = 0;
            while high < 128 >> length {
                lookup[tree][code | high << length] = length << 4 | symbol as u8;
                high += 1;
            }
            symbol += 1;
        }
        tree += 1;
    }
    lookup
};

/// A bundle's code: one of the sixteen trees and the order its symbols map to values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tree {
    table: u8,
    symbols: [u8; 16],
}

impl Tree {
    const PLAIN: Tree =
        Tree { table: 0, symbols: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15] };

    /// Reads a tree's description: its table, then its symbols, listed or shuffled.
    pub fn read(bits: &mut Bits) -> Tree {
        let table = bits.read(4) as u8;
        let mut tree = Tree { table, symbols: Tree::PLAIN.symbols };
        if table == 0 {
            return tree;
        }
        if bits.flag() {
            // Up to eight symbols listed first, the unlisted following in ascending order.
            let listed = bits.read(3) as usize + 1;
            let mut used = [false; 16];
            for slot in 0..listed {
                let symbol = bits.read(4) as u8;
                tree.symbols[slot] = symbol;
                used[usize::from(symbol)] = true;
            }
            let mut slot = listed;
            for symbol in 0..16u8 {
                if slot < 16 && !used[usize::from(symbol)] {
                    tree.symbols[slot] = symbol;
                    slot += 1;
                }
            }
        } else {
            let depth = bits.read(2);
            tree.symbols = shuffle(bits, depth);
        }
        assert!(tree.table < 16);
        assert!(tree.symbols.iter().all(|symbol| *symbol < 16), "symbols are nibbles");
        tree
    }

    /// Decodes one value.
    pub fn decode(&self, bits: &mut Bits) -> u8 {
        assert!(self.table < 16, "one of the sixteen trees");
        let entry = LOOKUP[usize::from(self.table)][bits.peek(7) as usize];
        let length = entry >> 4;
        assert!((1..=7).contains(&length), "every lookup entry is a code");
        bits.skip(u64::from(length));
        self.symbols[usize::from(entry & 15)]
    }
}

/// The shuffled order: starting from 0 to 15, `depth + 1` passes each merge neighbouring runs
/// of 1, 2, 4 then 8 symbols, a bit choosing for each place whether the first run's next symbol
/// (0) or the second's (1) comes next.
fn shuffle(bits: &mut Bits, depth: u32) -> [u8; 16] {
    assert!(depth < 4, "two bits");
    let mut order = Tree::PLAIN.symbols;
    for level in 0..=depth {
        let size = 1usize << level;
        let mut merged = [0u8; 16];
        for start in (0..16).step_by(2 * size) {
            let (mut first, mut second) = (start, start + size);
            let (first_end, second_end) = (start + size, start + 2 * size);
            for place in merged.iter_mut().skip(start).take(2 * size) {
                let take_first = if first == first_end {
                    false
                } else if second == second_end {
                    true
                } else {
                    !bits.flag()
                };
                if take_first {
                    *place = order[first];
                    first += 1;
                } else {
                    *place = order[second];
                    second += 1;
                }
            }
            assert!(first == first_end && second == second_end);
        }
        order = merged;
    }
    assert!(order.iter().map(|symbol| 1u32 << symbol).sum::<u32>() == 0xffff, "a permutation");
    order
}

/// One bundle's reading state for the current plane.
#[derive(Clone, Copy, Debug)]
struct Stream {
    /// The batch count's width.
    length_bits: u32,
    tree: Tree,
    /// Values decoded so far, and taken by blocks so far.
    filled: u32,
    taken: u32,
    /// A zero count ended the bundle for this plane.
    ended: bool,
    /// Where the bundle's values live in the decoder's memory, and how many it holds. The DC
    /// bundles hold 16-bit values, two bytes each.
    start: u32,
    capacity: u32,
}

/// Each bundle's capacity per eight-by-eight block of the luma plane, which bounds every plane.
const PER_BLOCK: [u32; 9] = [1, 1, 64, 8, 1, 1, 1, 1, 64];

/// `floor(log2(value)) + 1`, the bits that hold `value`.
fn bits_for(value: u32) -> u32 {
    assert!(value > 0);
    let bits = 32 - value.leading_zeros();
    assert!(value >> (bits - 1) == 1, "the top bit is set");
    bits
}

/// The bundles of the plane being decoded, their values in caller-provided memory.
#[derive(Debug)]
struct Bundles<'a> {
    memory: &'a mut [u8],
    streams: [Stream; 9],
    /// The colours' high-nibble trees, and the last high nibble.
    high: [Tree; 16],
    last_high: u8,
}

impl Bundles<'_> {
    /// Sets the batch widths for a plane `width` pixels wide in `columns` blocks, and reads
    /// every bundle's trees.
    fn start(&mut self, bits: &mut Bits, width: u32, columns: u32) {
        assert!((8..=WIDTH_MAX).contains(&width));
        assert!(columns > 0 && columns <= WIDTH_MAX / 8);
        let width = (width + 7) & !7;
        let widths = [
            bits_for((width >> 3) + 511),
            bits_for((width >> 4) + 511),
            bits_for(columns * 64 + 511),
            bits_for((columns << 3) + 511),
            bits_for((width >> 3) + 511),
            bits_for((width >> 3) + 511),
            bits_for((width >> 3) + 511),
            bits_for((width >> 3) + 511),
            bits_for(columns * 48 + 511),
        ];
        for source in SOURCES {
            if source == Source::Colors {
                for tree in &mut self.high {
                    *tree = Tree::read(bits);
                }
                self.last_high = 0;
            }
            let stream = &mut self.streams[source as usize];
            stream.tree = if matches!(source, Source::IntraDc | Source::InterDc) {
                Tree::PLAIN
            } else {
                Tree::read(bits)
            };
            stream.length_bits = widths[source as usize];
            stream.filled = 0;
            stream.taken = 0;
            stream.ended = false;
        }
        assert!(self.streams.iter().all(|s| s.length_bits >= 10 && s.length_bits <= 17));
    }

    /// The size of the next batch of `source`: 0 while the bundle still has values or once
    /// it has ended. Refuses a batch that would overflow the bundle.
    fn batch(&mut self, bits: &mut Bits, source: Source) -> Result<u32, Error> {
        let stream = &mut self.streams[source as usize];
        assert!(stream.taken <= stream.filled, "blocks take only what was decoded");
        assert!(stream.filled <= stream.capacity);
        if stream.ended || stream.filled > stream.taken {
            return Ok(0);
        }
        let count = bits.read(stream.length_bits);
        if count == 0 {
            stream.ended = true;
            return Ok(0);
        }
        if stream.filled + count > stream.capacity {
            return Err(Error::Corrupt);
        }
        Ok(count)
    }

    /// Appends `count` copies of `value` to a byte bundle; the batch checked the room.
    fn repeat(&mut self, source: Source, value: u8, count: u32) {
        assert!(!matches!(source, Source::IntraDc | Source::InterDc), "a byte bundle");
        let stream = &mut self.streams[source as usize];
        assert!(stream.filled + count <= stream.capacity);
        let at = (stream.start + stream.filled) as usize;
        self.memory[at..at + count as usize].fill(value);
        stream.filled += count;
    }

    /// Appends one DC value.
    fn push_dc(&mut self, source: Source, value: i32) {
        assert!(matches!(source, Source::IntraDc | Source::InterDc));
        assert!((-32768..=32767).contains(&value));
        let stream = &mut self.streams[source as usize];
        assert!(stream.filled < stream.capacity, "the batch checked the room");
        let at = (stream.start + 2 * stream.filled) as usize;
        self.memory[at..at + 2].copy_from_slice(&(value as i16).to_le_bytes());
        stream.filled += 1;
    }

    /// Reads a row's batch of block types (both kinds): values below 12 are types, 12 to 15
    /// repeat the last type 4, 8, 12 or 32 times.
    fn read_types(&mut self, bits: &mut Bits, source: Source) -> Result<(), Error> {
        assert!(matches!(source, Source::BlockTypes | Source::SubBlockTypes));
        let count = self.batch(bits, source)?;
        if count == 0 {
            return Ok(());
        }
        let end = self.streams[source as usize].filled + count;
        if bits.flag() {
            self.repeat(source, bits.read(4) as u8, count);
            return Ok(());
        }
        let tree = self.streams[source as usize].tree;
        let mut last = 0;
        while self.streams[source as usize].filled < end {
            let value = tree.decode(bits);
            if value < 12 {
                last = value;
                self.repeat(source, value, 1);
            } else {
                let run = u32::from(BLOCK_RUNS[usize::from(value - 12)]);
                if self.streams[source as usize].filled + run > end {
                    return Err(Error::Corrupt);
                }
                self.repeat(source, last, run);
            }
        }
        assert!(self.streams[source as usize].filled == end);
        Ok(())
    }

    /// Reads a row's colours: each a high nibble through the tree the last high nibble picks,
    /// then a low nibble through the bundle's tree.
    fn read_colors(&mut self, bits: &mut Bits, revision: u8) -> Result<(), Error> {
        let count = self.batch(bits, Source::Colors)?;
        if count == 0 {
            return Ok(());
        }
        let repeated = bits.flag();
        let values = if repeated { 1 } else { count };
        assert!(self.last_high < 16, "a nibble picks the tree");
        for _ in 0..values {
            self.last_high = self.high[usize::from(self.last_high)].decode(bits);
            let low = self.streams[Source::Colors as usize].tree.decode(bits);
            let mut value = self.last_high << 4 | low;
            if revision < b'i' {
                // Older revisions code a signed offset from mid grey.
                let magnitude = i32::from(value & 0x7f);
                let signed = if value & 0x80 != 0 { -magnitude } else { magnitude };
                value = (signed + 0x80) as u8;
            }
            let times = if repeated { count } else { 1 };
            self.repeat(Source::Colors, value, times);
        }
        assert!(self.last_high < 16);
        Ok(())
    }

    /// Reads a row's patterns: each a byte, its low nibble first.
    fn read_patterns(&mut self, bits: &mut Bits) -> Result<(), Error> {
        assert!(self.streams[Source::Pattern as usize].length_bits >= 10);
        let count = self.batch(bits, Source::Pattern)?;
        let tree = self.streams[Source::Pattern as usize].tree;
        let end = self.streams[Source::Pattern as usize].filled + count;
        for _ in 0..count {
            let low = tree.decode(bits);
            let high = tree.decode(bits);
            self.repeat(Source::Pattern, high << 4 | low, 1);
        }
        assert!(self.streams[Source::Pattern as usize].filled == end, "a byte each");
        Ok(())
    }

    /// Reads a row's motion offsets (signed nibbles) or run lengths (unsigned).
    fn read_small(&mut self, bits: &mut Bits, source: Source) -> Result<(), Error> {
        let signed = source != Source::Run;
        assert!(matches!(source, Source::XOffset | Source::YOffset | Source::Run));
        let count = self.batch(bits, source)?;
        if count == 0 {
            return Ok(());
        }
        let end = self.streams[source as usize].filled + count;
        let sign = |bits: &mut Bits, value: u8| -> u8 {
            if signed && value != 0 && bits.flag() { value.wrapping_neg() } else { value }
        };
        if bits.flag() {
            let value = bits.read(4) as u8;
            let value = sign(bits, value);
            self.repeat(source, value, count);
        } else {
            let tree = self.streams[source as usize].tree;
            for _ in 0..count {
                let value = tree.decode(bits);
                let value = sign(bits, value);
                self.repeat(source, value, 1);
            }
        }
        assert!(self.streams[source as usize].filled == end);
        Ok(())
    }

    /// Reads a row's DC values: the first whole, then groups of up to eight deltas, each group
    /// with its delta width (0: the value repeats).
    fn read_dcs(&mut self, bits: &mut Bits, source: Source) -> Result<(), Error> {
        let count = self.batch(bits, source)?;
        if count == 0 {
            return Ok(());
        }
        let signed = source == Source::InterDc;
        assert!(matches!(source, Source::IntraDc | Source::InterDc));
        let mut value = bits.read(DC_START_BITS - u32::from(signed)) as i32;
        if signed && value != 0 && bits.flag() {
            value = -value;
        }
        self.push_dc(source, value);
        let mut done = 1;
        while done < count {
            let group = (count - done).min(8);
            let width = bits.read(4);
            for _ in 0..group {
                if width != 0 {
                    let mut delta = bits.read(width) as i32;
                    if delta != 0 && bits.flag() {
                        delta = -delta;
                    }
                    value += delta;
                    if !(-32768..=32767).contains(&value) {
                        return Err(Error::Corrupt);
                    }
                }
                self.push_dc(source, value);
            }
            done += group;
        }
        assert!(done == count);
        Ok(())
    }

    /// Reads every bundle's batch for a block row, in the bundles' order.
    fn read_row(&mut self, bits: &mut Bits, revision: u8) -> Result<(), Error> {
        assert!((b'c'..=b'i').contains(&revision), "a revision the container accepted");
        assert!(self.streams.iter().all(|s| s.taken <= s.filled));
        self.read_types(bits, Source::BlockTypes)?;
        self.read_types(bits, Source::SubBlockTypes)?;
        self.read_colors(bits, revision)?;
        self.read_patterns(bits)?;
        self.read_small(bits, Source::XOffset)?;
        self.read_small(bits, Source::YOffset)?;
        self.read_dcs(bits, Source::IntraDc)?;
        self.read_dcs(bits, Source::InterDc)?;
        self.read_small(bits, Source::Run)
    }

    /// Takes the next value of a byte bundle.
    fn take(&mut self, source: Source) -> Result<u8, Error> {
        assert!(!matches!(source, Source::IntraDc | Source::InterDc), "a byte bundle");
        let stream = &mut self.streams[source as usize];
        if stream.taken >= stream.filled {
            return Err(Error::Corrupt);
        }
        assert!(stream.filled <= stream.capacity);
        let at = stream.start + stream.taken;
        stream.taken += 1;
        Ok(self.memory[at as usize])
    }

    /// Takes the next DC value.
    fn take_dc(&mut self, source: Source) -> Result<i32, Error> {
        assert!(matches!(source, Source::IntraDc | Source::InterDc), "a DC bundle");
        let stream = &mut self.streams[source as usize];
        if stream.taken >= stream.filled {
            return Err(Error::Corrupt);
        }
        assert!(stream.filled <= stream.capacity);
        let at = (stream.start + 2 * stream.taken) as usize;
        stream.taken += 1;
        Ok(i32::from(i16::from_le_bytes([self.memory[at], self.memory[at + 1]])))
    }
}

/// A picture's planes as the caller reads them.
#[derive(Clone, Copy, Debug)]
pub struct Planes<'a> {
    pub width: u32,
    pub height: u32,
    pub luma: &'a [u8],
    pub luma_stride: u32,
    /// Blue difference (U, Cb) and red difference (V, Cr), each half the size both ways.
    pub blue: &'a [u8],
    pub red: &'a [u8],
    pub chroma_stride: u32,
}

/// A movie's video decoder, its pictures and bundles in memory the caller provides.
#[derive(Debug)]
pub struct Decoder<'a> {
    width: u32,
    height: u32,
    revision: u8,
    /// Luma rows are this many bytes, and there are `rows` of them: multiples of 32, so a
    /// scaled block never leaves a plane.
    stride: u32,
    rows: u32,
    /// Two pictures, each luma then blue then red, then the bundles' values.
    memory: &'a mut [u8],
    current: u32,
    /// Where each bundle's values live in the memory after the pictures.
    layout: [Stream; 9],
    /// Frames decoded.
    pub decoded: u32,
}

/// The padded luma size of a `width` by `height` movie.
fn padded(width: u32, height: u32) -> (u32, u32) {
    assert!(width <= WIDTH_MAX && height <= HEIGHT_MAX);
    let padded = ((width + 31) & !31, (height + 31) & !31);
    assert!(padded.0 <= WIDTH_MAX && padded.1 <= HEIGHT_MAX, "the limits are multiples of 32");
    padded
}

impl<'a> Decoder<'a> {
    /// The bytes of memory a decoder for `width` by `height` video needs.
    pub fn memory_bytes(width: u32, height: u32) -> u32 {
        assert!(width <= WIDTH_MAX && height <= HEIGHT_MAX);
        let (stride, rows) = padded(width, height);
        let blocks = stride / 8 * (rows / 8);
        let bundles: u32 = PER_BLOCK.iter().map(|per| per * blocks).sum::<u32>() + 2 * blocks;
        assert!(bundles == 144 * blocks, "the bundles' bytes per block");
        2 * (stride * rows * 3 / 2) + bundles
    }

    /// A decoder for `width` by `height` video of `revision` in `memory` (at least
    /// [`Decoder::memory_bytes`]), both pictures black.
    pub fn new(
        width: u32,
        height: u32,
        revision: u8,
        memory: &'a mut [u8],
    ) -> Result<Decoder<'a>, Error> {
        if width == 0 || height == 0 || width > WIDTH_MAX || height > HEIGHT_MAX {
            return Err(Error::Unsupported);
        }
        if (memory.len() as u64) < u64::from(Decoder::memory_bytes(width, height)) {
            return Err(Error::Unsupported);
        }
        let (stride, rows) = padded(width, height);
        let luma = stride * rows;
        let (pictures, rest) = memory.split_at_mut(3 * luma as usize);
        let rest_bytes = rest.len() as u32;
        for picture in pictures.chunks_exact_mut((luma * 3 / 2) as usize) {
            picture[..luma as usize].fill(0);
            picture[luma as usize..].fill(128);
        }
        let blocks = stride / 8 * (rows / 8);
        let mut streams = [STREAM; 9];
        let mut start = 0;
        for (stream, per) in streams.iter_mut().zip(PER_BLOCK) {
            stream.start = start;
            stream.capacity = per * blocks;
            start += per * blocks;
        }
        // The DC bundles' values take two bytes: their areas move up past the single ones.
        streams[Source::InterDc as usize].start += blocks;
        streams[Source::Run as usize].start += 2 * blocks;
        assert!(start + 2 * blocks <= rest_bytes);
        let width_of = |index: usize| if index == 6 || index == 7 { 2 } else { 1 };
        let ends = streams.iter().enumerate().map(|(i, s)| s.start + width_of(i) * s.capacity);
        assert!(ends.max() == Some(start + 2 * blocks), "the run bundle ends the memory used");
        Ok(Decoder {
            width,
            height,
            revision,
            stride,
            rows,
            memory,
            current: 0,
            layout: streams,
            decoded: 0,
        })
    }

    /// Ends the decoder, handing its memory back for the next movie.
    pub fn into_memory(self) -> &'a mut [u8] {
        assert!(self.current < 2);
        assert!(
            self.memory.len() as u64 >= u64::from(Decoder::memory_bytes(self.width, self.height))
        );
        self.memory
    }

    /// The last decoded picture.
    pub fn planes(&self) -> Planes<'_> {
        let luma = (self.stride * self.rows) as usize;
        let picture = &self.memory[self.current as usize * luma * 3 / 2..][..luma * 3 / 2];
        let (luma_plane, chroma) = picture.split_at(luma);
        let (blue, red) = chroma.split_at(luma / 4);
        assert!(blue.len() == red.len() && blue.len() * 4 == luma_plane.len());
        assert!(self.current < 2);
        Planes {
            width: self.width,
            height: self.height,
            luma: luma_plane,
            luma_stride: self.stride,
            blue,
            red,
            chroma_stride: self.stride / 2,
        }
    }

    /// Decodes one frame's video packet into a new picture, the previous one its reference.
    pub fn decode(&mut self, packet: &[u8]) -> Result<(), Error> {
        let mut bits = Bits::new(packet);
        assert!(self.current < 2, "two pictures");
        assert!((b'c'..=b'i').contains(&self.revision));
        self.current ^= 1;
        if self.revision >= b'i' {
            // The offset of the chroma data, which a sequential reader does not need.
            bits.skip(32);
        }
        for plane in 0..3u32 {
            // From revision `h` the second plane in the packet is the red difference.
            let target = if plane == 0 || self.revision < b'h' { plane } else { plane ^ 3 };
            self.decode_plane(&mut bits, target)?;
            if bits.left() == 0 {
                break;
            }
        }
        if bits.overrun() {
            return Err(Error::Truncated);
        }
        self.decoded += 1;
        Ok(())
    }

    /// Decodes one plane (0 luma, 1 blue, 2 red) row by row.
    fn decode_plane(&mut self, bits: &mut Bits, plane: u32) -> Result<(), Error> {
        assert!(plane < 3);
        let chroma = plane != 0;
        let shift = u32::from(chroma);
        let (columns, block_rows) = if chroma {
            ((self.width + 15) >> 4, (self.height + 15) >> 4)
        } else {
            ((self.width + 7) >> 3, (self.height + 7) >> 3)
        };
        let stride = self.stride >> shift;
        // The plane's place in each picture, and the two pictures as current and previous.
        let luma = (self.stride * self.rows) as usize;
        let (pictures, rest) = self.memory.split_at_mut(luma * 3);
        let mut bundles =
            Bundles { memory: rest, streams: self.layout, high: [Tree::PLAIN; 16], last_high: 0 };
        bundles.start(bits, (self.width >> shift).max(8), columns);
        let offset = match plane {
            0 => 0,
            1 => luma,
            _ => luma + luma / 4,
        };
        let size = if chroma { luma / 4 } else { luma };
        let (first, second) = pictures.split_at_mut(luma * 3 / 2);
        let (current, previous) =
            if self.current == 0 { (first, &*second) } else { (second, &*first) };
        let mut target = blocks::Plane {
            pixels: &mut current[offset..offset + size],
            reference: &previous[offset..offset + size],
            stride,
            rows: self.rows >> shift,
        };
        for row in 0..block_rows {
            bundles.read_row(bits, self.revision)?;
            blocks::decode_row(&mut bundles, bits, &mut target, row, columns)?;
            if bits.overrun() {
                return Err(Error::Truncated);
            }
        }
        bits.align_32();
        assert!(block_rows * 8 <= self.rows >> shift, "the rows fit the padded plane");
        Ok(())
    }
}

/// An empty bundle.
const STREAM: Stream = Stream {
    length_bits: 1,
    tree: Tree::PLAIN,
    filled: 0,
    taken: 0,
    ended: true,
    start: 0,
    capacity: 0,
};
