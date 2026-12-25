//! Civilization files (`Data\Civilizations\*.civ`, and the player's own under
//! `Users\<name>\Civilizations\`): a civilization made in the Civilization Builder, as
//! `FUN_006685be` reads it. All values are little-endian `u32`:
//!
//! 1. the name's length, then that many bytes of name (no terminator; the reader's buffer
//!    holds 512);
//! 2. a count, then that many ids: the civilization's chosen bonuses, each a civilization
//!    power `category << 6 | slot` (`FUN_006699f0`): `category` is a position among the
//!    `dbcivilization` records in use (index above 0), `slot` one of its 37 bonuses (1..=37).
//!
//! The file ends there. The shipped ones are 58 to 75 bytes.

/// The reader's name buffer (`FUN_006685be` zeroes 0x200 bytes).
pub const NAME_BYTES_MAX: u32 = 0x200;
/// More bonuses than any civilization could afford; the shipped ones choose at most 14.
pub const BONUS_COUNT_MAX: u32 = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The file ends inside a field.
    Truncated,
    /// The name is longer than the reader's buffer, or the count larger than [`BONUS_COUNT_MAX`].
    TooLarge,
    /// Bytes follow the last bonus.
    Trailing,
}

/// A civilization: its name and its bonuses (civilization powers), borrowed from the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Civilization<'a> {
    pub name: &'a [u8],
    bonuses: &'a [u8],
}

impl<'a> Civilization<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Civilization<'a>, Error> {
        let name_length = word(bytes, 0)?;
        if name_length > NAME_BYTES_MAX {
            return Err(Error::TooLarge);
        }
        let name_end = 4 + name_length;
        let name = bytes.get(4..crate::index(name_end)).ok_or(Error::Truncated)?;
        let count = word(bytes, name_end)?;
        if count > BONUS_COUNT_MAX {
            return Err(Error::TooLarge);
        }
        let first = name_end + 4;
        let end = first + count * 4;
        let bonuses = bytes.get(crate::index(first)..crate::index(end)).ok_or(Error::Truncated)?;
        if bytes.len() != crate::index(end) {
            return Err(Error::Trailing);
        }
        assert_eq!(bonuses.len(), crate::index(count * 4));
        assert_eq!(name.len(), crate::index(name_length));
        assert!(name.len() <= crate::index(NAME_BYTES_MAX), "the reader's buffer holds it");
        assert!(count <= BONUS_COUNT_MAX);
        Ok(Civilization { name, bonuses })
    }

    /// The bonuses' civilization powers, in file order.
    pub fn bonuses(&self) -> impl Iterator<Item = i32> + 'a {
        assert_eq!(self.bonuses.len() % 4, 0, "whole ids");
        assert!(self.bonuses.len() <= crate::index(BONUS_COUNT_MAX * 4), "parse bounded it");
        self.bonuses.chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]))
    }

    pub fn bonus_count(&self) -> u32 {
        let count = u32::try_from(self.bonuses.len() / 4).expect("bounded by BONUS_COUNT_MAX");
        assert!(count <= BONUS_COUNT_MAX);
        assert_eq!(crate::index(count * 4), self.bonuses.len(), "whole ids");
        count
    }
}

fn word(bytes: &[u8], offset: u32) -> Result<u32, Error> {
    let end = offset.checked_add(4).ok_or(Error::Truncated)?;
    let field = bytes.get(crate::index(offset)..crate::index(end)).ok_or(Error::Truncated)?;
    assert_eq!(field.len(), 4);
    assert_eq!(end - offset, 4);
    Ok(u32::from_le_bytes([field[0], field[1], field[2], field[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file is read field by field, and every way of cutting or padding it is an error.
    #[test]
    fn reads_a_civilization_and_rejects_damage() {
        let file = [
            7, 0, 0, 0, b'E', b'n', b'g', b'l', b'a', b'n', b'd', 2, 0, 0, 0, 197, 0, 0, 0, 0x11,
            6, 0, 0,
        ];
        let civilization = Civilization::parse(&file).unwrap();
        assert_eq!(civilization.name, b"England");
        let mut bonuses = civilization.bonuses();
        assert_eq!((bonuses.next(), bonuses.next(), bonuses.next()), (Some(197), Some(1553), None));
        for cut in 0..file.len() {
            assert_eq!(Civilization::parse(&file[..cut]), Err(Error::Truncated), "{cut}");
        }
        let mut longer = file.to_vec();
        longer.push(0);
        assert_eq!(Civilization::parse(&longer), Err(Error::Trailing));
        let huge = [0xff, 0xff, 0, 0];
        assert_eq!(Civilization::parse(&huge), Err(Error::TooLarge));
    }
}
