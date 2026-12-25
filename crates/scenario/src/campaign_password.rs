//! A campaign's password as the file keeps it: `UEEncryptUString` (10061b3b) and
//! `UEDecryptUString` (10061ea3) of `Low-Level Engine.dll`, which `EECampaign::Save`
//! (`FUN_00672e9f`) and the loader (`FUN_00672e2d`) call (`notes/scenario-editor.md` 7).
//!
//! The text is a run of eight-digit upper case hexadecimal words, each a 32-bit value rotated
//! left by 3 and exclusive-or'd with `0xb7b226bd` (`FUN_10061493`, key 0 of the table at
//! 100d8df8; `FUN_100614d0` undoes it): the text's length, the length padded with spaces to a
//! multiple of four, the padded text four characters to a word (first character highest), and a
//! checksum, the sum of the bytes of both lengths and of every padded character (as signed
//! chars).
//!
//! Decrypting returns the text with the padding cut off at the first word's length. The
//! original's `GetSubstring` call is shown without its length in the decompilation, so that
//! the padding is cut off is the reading that lets a typed password equal a stored one
//! **[likely]**.

use crate::{Error, index};

/// The rotation of the first key pair (100d8df8) and its mask (100d8dfc).
const ROTATION: u32 = 3;
const MASK: u32 = 0xb7b2_26bd;
/// The longest password the editor's box takes (`notes/scenario-editor.md` 7.1).
pub const TEXT_BYTES_MAX: u32 = 32;
/// The characters of one word.
const WORD_DIGITS: u32 = 8;
/// The most bytes an encrypted password takes: three words around the padded text's words.
pub const ENCRYPTED_BYTES_MAX: u32 = WORD_DIGITS * (3 + TEXT_BYTES_MAX / 4);

const _: () = assert!(ENCRYPTED_BYTES_MAX == 88);
const _: () = assert!(TEXT_BYTES_MAX % 4 == 0);

/// The text padded to a multiple of four: the characters it needs to be.
fn padding(length: u32) -> u32 {
    assert!(length <= TEXT_BYTES_MAX, "the box's limit");
    (4 - (length & 3)) & 3
}

/// `FUN_10061493`: `value` as a word of eight upper case digits written at `out[at..]`.
fn put_word(value: u32, out: &mut [u8], at: u32) {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    let word = value.rotate_left(ROTATION) ^ MASK;
    let at = index(at);
    assert!(at + 8 <= out.len(), "a whole word fits");
    for digit in 0..8u32 {
        out[at + index(digit)] = DIGITS[index((word >> (28 - 4 * digit)) & 15)];
    }
    assert!(out[at..at + 8].iter().all(u8::is_ascii_hexdigit), "eight digits");
}

/// `FUN_100614d0`: the word of eight digits at `text[at..]`, or `None` for a digit that is not
/// hexadecimal or a text too short.
fn get_word(text: &[u8], at: u32) -> Option<u32> {
    let start = index(at);
    assert!(at % 8 == 0, "words lie on eight-digit steps");
    let digits = text.get(start..start.checked_add(8)?)?;
    let mut word = 0u32;
    for digit in digits {
        word = (word << 4) | char::from(*digit).to_digit(16)?;
    }
    Some((word ^ MASK).rotate_right(ROTATION))
}

/// The checksum: the bytes of both lengths and every padded character as a signed char.
fn checksum(length: u32, padded_length: u32, padded: impl Iterator<Item = u8>) -> u32 {
    assert!(padded_length >= length, "padding only adds");
    assert!(padded_length - length < 4, "up to three spaces");
    let bytes = |value: u32| value.to_le_bytes().iter().map(|b| u32::from(*b)).sum::<u32>();
    let mut sum = bytes(length).wrapping_add(bytes(padded_length));
    for character in padded {
        sum = sum.wrapping_add(i32::from(character as i8) as u32);
    }
    sum
}

/// The padded text's character `place`: the text, then spaces.
fn padded_at(text: &[u8], place: u32) -> u8 {
    assert!(place < TEXT_BYTES_MAX + 4, "within the padded text");
    text.get(index(place)).copied().unwrap_or(b' ')
}

/// `UEEncryptUString`: `text` encrypted into `out`; the bytes written, `24 + 2 * padded`. A
/// text over [`TEXT_BYTES_MAX`] or an `out` under [`ENCRYPTED_BYTES_MAX`] is refused.
pub fn encrypt(text: &[u8], out: &mut [u8]) -> Result<u32, Error> {
    let length = u32::try_from(text.len()).map_err(|_| Error::TooLarge)?;
    if length > TEXT_BYTES_MAX {
        return Err(Error::TooLarge);
    }
    if out.len() < index(ENCRYPTED_BYTES_MAX) {
        return Err(Error::Truncated);
    }
    let padded_length = length + padding(length);
    put_word(length, out, 0);
    put_word(padded_length, out, 8);
    let mut at = 16;
    let mut place = 0;
    while place < padded_length {
        // The characters are signed ints joined with shifts and ors, as the original does.
        let mut word = 0i32;
        for step in 0..4 {
            word = (word << 8) | i32::from(padded_at(text, place + step) as i8);
        }
        put_word(word as u32, out, at);
        at += WORD_DIGITS;
        place += 4;
    }
    let padded = (0..padded_length).map(|i| padded_at(text, i));
    put_word(checksum(length, padded_length, padded), out, at);
    at += WORD_DIGITS;
    assert!(at == 24 + 2 * padded_length, "three words and the text's");
    assert!(at <= ENCRYPTED_BYTES_MAX, "within the buffer");
    Ok(at)
}

/// `UEDecryptUString`: the password inside `encrypted` written to `out`, its length. A text
/// whose words do not read, whose lengths disagree or whose checksum is wrong (the original
/// returns false) is [`Error::BadChunk`].
pub fn decrypt(encrypted: &[u8], out: &mut [u8]) -> Result<u32, Error> {
    let length = get_word(encrypted, 0).ok_or(Error::BadChunk)?;
    let padded_length = get_word(encrypted, 8).ok_or(Error::BadChunk)?;
    if length > TEXT_BYTES_MAX || padded_length != length + padding(length) {
        return Err(Error::BadChunk);
    }
    if out.len() < index(TEXT_BYTES_MAX) {
        return Err(Error::Truncated);
    }
    let mut padded = [0u8; TEXT_BYTES_MAX as usize];
    for word_at in (0..padded_length / 4).map(|w| 16 + w * WORD_DIGITS) {
        let word = get_word(encrypted, word_at).ok_or(Error::BadChunk)?;
        let first = index((word_at - 16) / 2);
        padded[first..first + 4].copy_from_slice(&word.to_be_bytes());
    }
    let padded = &padded[..index(padded_length)];
    let sum = checksum(length, padded_length, padded.iter().copied());
    let kept = get_word(encrypted, 16 + padded_length * 2).ok_or(Error::BadChunk)?;
    if kept != sum {
        return Err(Error::BadChunk);
    }
    out[..index(length)].copy_from_slice(&padded[..index(length)]);
    assert!(length <= TEXT_BYTES_MAX, "within the box's limit");
    Ok(length)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(value: u32) -> [u8; 8] {
        let mut out = [0u8; 8];
        put_word(value, &mut out, 0);
        out
    }

    /// The word of eight digits: 0 is the key itself and a one rotates to 8 before the
    /// key is applied, checked against the arithmetic of `FUN_10061493`.
    #[test]
    fn a_word_is_rotated_left_and_masked() {
        assert_eq!(&word(0), b"B7B226BD");
        assert_eq!(&word(1), b"B7B226B5");
        assert_eq!(get_word(&word(0x1234_5678), 0), Some(0x1234_5678));
        assert_eq!(get_word(b"B7B226B", 0), None, "seven digits");
        assert_eq!(get_word(b"B7B226BG", 0), None, "not hexadecimal");
    }

    /// "abc" is one word of "abc " padded: the lengths 3 and 4, the word 0x61626320 and a
    /// checksum of 3 + 4 + 0x61 + 0x62 + 0x63 + 0x20, each a word as above.
    #[test]
    fn a_password_is_its_lengths_its_words_and_a_checksum() {
        let mut out = [0u8; ENCRYPTED_BYTES_MAX as usize];
        let written = encrypt(b"abc", &mut out).unwrap();
        assert_eq!(written, 32);
        let sum = 3 + 4 + 0x61 + 0x62 + 0x63 + 0x20;
        let expected = [word(3), word(4), word(0x6162_6320), word(sum)].concat();
        assert_eq!(&out[..32], &expected[..]);
    }

    /// Every length to the limit reads back, the empty one too, with the padding cut off; a
    /// changed digit fails the checksum or the words.
    #[test]
    fn a_password_reads_back_and_a_changed_one_does_not() {
        let text = b"Open sesame, a password 12345678";
        let mut out = [0u8; ENCRYPTED_BYTES_MAX as usize];
        let mut back = [0u8; TEXT_BYTES_MAX as usize];
        for length in 0..=text.len() {
            let written = encrypt(&text[..length], &mut out).unwrap();
            let read = decrypt(&out[..written as usize], &mut back).unwrap();
            assert_eq!(&back[..read as usize], &text[..length]);
        }
        let written = encrypt(b"hello", &mut out).unwrap();
        out[20] = if out[20] == b'0' { b'1' } else { b'0' };
        assert_eq!(decrypt(&out[..written as usize], &mut back), Err(Error::BadChunk));
        assert_eq!(decrypt(b"", &mut back), Err(Error::BadChunk), "nothing to read");
    }

    /// The limit is refused at the edge.
    #[test]
    fn a_long_password_is_refused() {
        let mut out = [0u8; ENCRYPTED_BYTES_MAX as usize];
        assert_eq!(encrypt(&[b'a'; 33], &mut out), Err(Error::TooLarge));
        assert_eq!(encrypt(b"a", &mut out[..10]), Err(Error::Truncated));
    }
}
