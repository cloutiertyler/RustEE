//! The bit reader both codecs use: a packet is a run of little-endian 32-bit words read from
//! each word's lowest bit up, which is the same as reading bytes in order, each from its
//! lowest bit. A read past the end gives zero bits and marks the reader overrun, so a damaged
//! packet ends in an error rather than a panic.

/// A reader over one packet's bytes.
#[derive(Debug, Clone)]
pub struct Bits<'a> {
    bytes: &'a [u8],
    /// The next bit, counted from the packet's start.
    position: u64,
    overrun: bool,
}

impl<'a> Bits<'a> {
    /// A reader at the first bit of `bytes`.
    pub fn new(bytes: &'a [u8]) -> Bits<'a> {
        assert!(bytes.len() < 1 << 28, "a packet is far smaller than 256 MB");
        let bits = Bits { bytes, position: 0, overrun: false };
        assert!(bits.left() == bytes.len() as u64 * 8);
        bits
    }

    /// Bits left before the end (zero once past it).
    pub fn left(&self) -> u64 {
        let length = self.bytes.len() as u64 * 8;
        assert!(self.overrun == (self.position > length), "overrun exactly when past the end");
        length.saturating_sub(self.position)
    }

    /// Whether a read went past the end.
    pub fn overrun(&self) -> bool {
        assert!(!self.overrun || self.left() == 0, "nothing is left once overrun");
        self.overrun
    }

    /// The next `count` bits (at most 32) without moving, the first bit lowest.
    pub fn peek(&self, count: u32) -> u32 {
        assert!(count <= 32, "a word at most");
        if count == 0 {
            return 0;
        }
        let byte = self.position / 8;
        let shift = self.position % 8;
        // Five bytes hold any 32 bits that start inside the first.
        let mut window: u64 = 0;
        for (index, value) in
            self.bytes.iter().skip(usize::try_from(byte).unwrap_or(usize::MAX)).take(5).enumerate()
        {
            window |= u64::from(*value) << (8 * index);
        }
        let value = (window >> shift) & ((1u64 << count) - 1);
        assert!(value <= u64::from(u32::MAX), "a masked word");
        u32::try_from(value).unwrap_or(u32::MAX)
    }

    /// Moves past `count` bits.
    pub fn skip(&mut self, count: u64) {
        assert!(count <= 1 << 32, "a skip within a packet");
        self.position += count;
        if self.position > self.bytes.len() as u64 * 8 {
            self.overrun = true;
        }
        assert!(self.overrun || self.left() <= self.bytes.len() as u64 * 8);
    }

    /// Reads `count` bits (at most 32), the first bit lowest.
    pub fn read(&mut self, count: u32) -> u32 {
        assert!(count <= 32, "a word at most");
        let value = self.peek(count);
        self.skip(u64::from(count));
        assert!(count == 32 || value < 1 << count, "the value fits its width");
        value
    }

    /// Reads one bit as a flag.
    pub fn flag(&mut self) -> bool {
        let bit = self.read(1);
        assert!(bit <= 1, "one bit");
        bit == 1
    }

    /// Moves to the next multiple of 32 bits, where each plane and audio block ends.
    pub fn align_32(&mut self) {
        let rest = self.position % 32;
        assert!(rest < 32);
        if rest != 0 {
            self.skip(32 - rest);
        }
        assert!(self.position % 32 == 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bits come from each byte's lowest bit up, and a value spans bytes low part first.
    #[test]
    fn bits_are_read_lowest_first() {
        let mut bits = Bits::new(&[0b1011_0110, 0xff, 0x01]);
        assert_eq!(bits.read(1), 0);
        assert_eq!(bits.read(3), 0b011);
        assert_eq!(bits.read(8), 0xfb);
        assert!(!bits.overrun());
        bits.align_32();
        assert!(bits.overrun(), "24 bits, aligned to 32");
        assert_eq!(bits.read(8), 0, "past the end reads zero");
    }

    /// A 32-bit read at an odd offset takes its top bits from the fifth byte.
    #[test]
    fn a_word_reads_across_five_bytes() {
        let mut bits = Bits::new(&[0xff, 0x00, 0x00, 0x00, 0x08]);
        bits.skip(4);
        assert_eq!(bits.read(32), 0x8000_000f);
        assert_eq!(bits.left(), 4);
    }
}
