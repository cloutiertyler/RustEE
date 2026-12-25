//! Writing little-endian fields into a caller's buffer as the original's persistent stream
//! writes them (`UPersistentStream`'s save slots: bytes, half words, words, floats and
//! `UString::Save`), failing cleanly when the buffer is full.

use crate::{Error, STRING_BYTES_MAX, index};

/// Writes fields in order into `bytes`, from `at`.
#[derive(Debug)]
pub(crate) struct Writer<'a> {
    pub(crate) bytes: &'a mut [u8],
    pub(crate) at: u32,
}

impl<'a> Writer<'a> {
    pub(crate) fn new(bytes: &'a mut [u8]) -> Writer<'a> {
        let writer = Writer { bytes, at: 0 };
        assert_eq!(writer.at, 0, "from the first byte");
        writer
    }

    pub(crate) fn put(&mut self, value: &[u8]) -> Result<(), Error> {
        let length = u32::try_from(value.len()).map_err(|_| Error::TooLarge)?;
        let end = self.at.checked_add(length).ok_or(Error::TooLarge)?;
        let target = self.bytes.get_mut(index(self.at)..index(end)).ok_or(Error::OutputSmall)?;
        target.copy_from_slice(value);
        assert_eq!(target, value, "copied");
        self.at = end;
        assert!(index(self.at) <= self.bytes.len(), "inside the buffer");
        Ok(())
    }

    pub(crate) fn u8(&mut self, value: u8) -> Result<(), Error> {
        let before = self.at;
        self.put(&[value])?;
        assert_eq!(self.at, before + 1, "a byte");
        Ok(())
    }

    pub(crate) fn u16(&mut self, value: u16) -> Result<(), Error> {
        let before = self.at;
        self.put(&value.to_le_bytes())?;
        assert_eq!(self.at, before + 2, "a half word");
        Ok(())
    }

    pub(crate) fn u32(&mut self, value: u32) -> Result<(), Error> {
        let before = self.at;
        self.put(&value.to_le_bytes())?;
        assert_eq!(self.at, before + 4, "a word");
        assert_eq!(self.bytes[index(before)..index(self.at)], value.to_le_bytes(), "the value");
        Ok(())
    }

    pub(crate) fn i32(&mut self, value: i32) -> Result<(), Error> {
        let bits = u32::from_le_bytes(value.to_le_bytes());
        assert_eq!(bits >= 1 << 31, value < 0, "the same bits");
        self.u32(bits)
    }

    /// A float by its bits, so a NaN's payload is written as it was read.
    pub(crate) fn f32(&mut self, value: f32) -> Result<(), Error> {
        let bits = value.to_bits();
        assert_eq!(f32::from_bits(bits).to_bits(), bits, "the bits round-trip");
        self.u32(bits)
    }

    /// A `UString` as `UString::Save` writes it: the length with the NUL, the bytes, the NUL.
    /// `Cursor::string` drops that NUL, so a string read and written again is the same bytes.
    pub(crate) fn string(&mut self, text: &[u8]) -> Result<(), Error> {
        if text.len() >= index(STRING_BYTES_MAX) {
            return Err(Error::Malformed);
        }
        let length = u32::try_from(text.len() + 1).map_err(|_| Error::TooLarge)?;
        self.u32(length)?;
        self.put(text)?;
        self.u8(0)?;
        assert!(self.at >= 5, "a length and a NUL at least");
        assert!(length <= STRING_BYTES_MAX, "a bounded string");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each field is written little-endian where the last ended, a string with its length and
    /// NUL, and a full buffer refuses the field that does not fit without writing part of it.
    #[test]
    fn fields_are_written_in_order() {
        let mut bytes = [0u8; 20];
        let mut writer = Writer::new(&mut bytes);
        writer.u8(7).unwrap();
        writer.u16(0x0102).unwrap();
        writer.i32(-2).unwrap();
        writer.string(b"ab").unwrap();
        assert_eq!(writer.at, 1 + 2 + 4 + 4 + 3);
        assert_eq!(writer.u32(1), Ok(()));
        assert_eq!(writer.f32(1.0), Err(Error::OutputSmall), "two bytes left");
        assert_eq!(writer.at, 18, "nothing of the refused field");
        assert_eq!(bytes[..14], [7, 2, 1, 0xfe, 0xff, 0xff, 0xff, 3, 0, 0, 0, b'a', b'b', 0]);
    }
}
