//! Chat as simulation state (`notes/triggers.md` 2.2 and 3): the original's in-game chat is an
//! ordered message (`EEMInGameChat`, 0x7d) that every peer executes in its communications tick,
//! and its `Execute` (004b78c7) copies the text into the trigger manager's chat buffer
//! (`DAT_00918e24 + 0xc0`, a string), whoever hears the line. The buffer holds the last line
//! executed, and each trigger pass clears it after its effects, so a chat condition (kind 7)
//! sees what was typed since the last pass. The port carries the line in
//! [`crate::command::Action::Chat`] and keeps the buffer in the world ([`World::chat`]).
//!
//! A chat condition (`FUN_005aa80b` case 7, read from the disassembly at 005aac34) copies its
//! text (`+0x2c`) and the buffer, lower-cases both with `_mbslwr`, and holds when the buffer
//! contains the text (`UString::Find` returns the haystack's length when it finds nothing).

use crate::world::World;

/// The longest chat line the simulation carries, in bytes: a longer line is cut **[port: the
/// original carries the whole line; 64 keeps a command small]**.
pub const LINE_BYTES_MAX: usize = 64;
/// [`LINE_BYTES_MAX`] as the wire counts.
pub const LINE_BYTES_MAX_U32: u32 = 64;
const _: () = assert!(LINE_BYTES_MAX_U32 as usize == LINE_BYTES_MAX, "one bound");
/// The longest text a chat condition may test in the port; a longer one is not simulated.
pub const NEEDLE_BYTES_MAX: usize = 32;

const _: () = assert!(LINE_BYTES_MAX <= u8::MAX as usize, "a length in a byte");
const _: () = assert!(NEEDLE_BYTES_MAX <= LINE_BYTES_MAX, "a needle fits a line");

/// A chat line's bytes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Line {
    bytes: [u8; LINE_BYTES_MAX],
    length: u8,
}

/// A chat condition's text: at most [`NEEDLE_BYTES_MAX`] bytes, or marked too long.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Needle {
    bytes: [u8; NEEDLE_BYTES_MAX],
    length: u8,
    /// The text was longer than the port keeps.
    pub too_long: bool,
}

impl core::fmt::Debug for Line {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.debug_tuple("Line").field(&self.bytes()).finish()
    }
}

impl Default for Line {
    fn default() -> Line {
        Line::EMPTY
    }
}

impl Line {
    /// No line: the buffer after a pass.
    pub const EMPTY: Line = Line { bytes: [0; LINE_BYTES_MAX], length: 0 };

    /// The line `text`; `None` past [`LINE_BYTES_MAX`] bytes.
    pub fn new(text: &[u8]) -> Option<Line> {
        if text.len() > LINE_BYTES_MAX {
            return None;
        }
        let mut line = Line::EMPTY;
        line.bytes[..text.len()].copy_from_slice(text);
        line.length = u8::try_from(text.len()).expect("checked above");
        assert_eq!(line.bytes(), text, "the bytes as given");
        assert!(usize::from(line.length) <= LINE_BYTES_MAX);
        Some(line)
    }

    /// The line's bytes.
    pub fn bytes(&self) -> &[u8] {
        assert!(usize::from(self.length) <= LINE_BYTES_MAX, "a length within the buffer");
        &self.bytes[..usize::from(self.length)]
    }

    /// Whether the line, lower-cased, contains `needle` lower-cased (`_mbslwr` on both, then
    /// `UString::Find` from 0): an empty needle is found in any line but an empty one.
    pub fn contains(&self, needle: &Needle) -> bool {
        let (haystack, needle) = (self.bytes(), needle.bytes());
        if haystack.is_empty() {
            return false;
        }
        let found = needle.len() <= haystack.len()
            && haystack.windows(needle.len().max(1)).any(|window| {
                needle.is_empty()
                    || window.iter().zip(needle).all(|(a, b)| a.eq_ignore_ascii_case(b))
            });
        assert!(!found || needle.len() <= haystack.len(), "a needle within the line");
        found
    }
}

impl Needle {
    /// A condition's text; marked too long past [`NEEDLE_BYTES_MAX`] bytes.
    pub fn new(text: &[u8]) -> Needle {
        let mut needle = Needle::default();
        if text.len() > NEEDLE_BYTES_MAX {
            needle.too_long = true;
            return needle;
        }
        needle.bytes[..text.len()].copy_from_slice(text);
        needle.length = u8::try_from(text.len()).expect("checked above");
        assert_eq!(needle.bytes(), text, "the bytes as given");
        assert!(!needle.too_long);
        needle
    }

    /// The text's bytes.
    pub fn bytes(&self) -> &[u8] {
        assert!(usize::from(self.length) <= NEEDLE_BYTES_MAX, "a length within the buffer");
        &self.bytes[..usize::from(self.length)]
    }
}

impl World<'_> {
    /// The chat buffer: the last line executed since the trigger pass cleared it.
    pub fn chat(&self) -> &Line {
        assert!(self.chat.bytes().len() <= LINE_BYTES_MAX);
        &self.chat
    }

    /// `EEMInGameChat::Execute` (004b78c7): the line replaces the buffer, whoever says it and
    /// whoever hears it (who hears it is presentation, `lockstep::original_chat`).
    pub(crate) fn order_chat(&mut self, player: u8, line: Line) {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player's line");
        self.chat = line;
        assert_eq!(self.chat, line, "the buffer holds the line");
    }

    /// The pass's last step (`notes/triggers.md` 2.2, 4): the buffer is emptied.
    pub(crate) fn clear_chat(&mut self) {
        self.chat = Line::EMPTY;
        assert!(self.chat.bytes().is_empty(), "emptied");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The test ignores case on both sides and finds the text anywhere in the line; an empty
    /// line holds nothing, and an empty text is in any other line. A text longer than the
    /// port keeps is marked, and a line longer than the wire's is refused.
    #[test]
    fn a_line_contains_a_text_whatever_its_case() {
        let line = Line::new(b"Please send HELP now").unwrap();
        assert!(line.contains(&Needle::new(b"help")));
        assert!(line.contains(&Needle::new(b"please SEND")));
        assert!(!line.contains(&Needle::new(b"helps")));
        assert!(line.contains(&Needle::new(b"")));
        assert!(!Line::EMPTY.contains(&Needle::new(b"")));
        assert!(!Line::new(b"he").unwrap().contains(&Needle::new(b"help")));
        assert!(Needle::new(&[b'a'; NEEDLE_BYTES_MAX + 1]).too_long);
        assert!(Line::new(&[b'a'; LINE_BYTES_MAX + 1]).is_none());
        assert_eq!(Line::new(b"gg").unwrap().bytes(), b"gg");
    }

    /// The original's find runs over the lower-cased line from offset 0: a text equal to the
    /// line, at its start and at its end is found; one a byte longer than the line is not.
    /// Bytes past ASCII compare as they are (`_mbslwr` leaves them for the code page).
    #[test]
    fn the_text_is_found_at_the_ends_and_only_whole() {
        let line = Line::new(b"Hello World").unwrap();
        assert!(line.contains(&Needle::new(b"hello world")), "the whole line");
        assert!(line.contains(&Needle::new(b"HELLO")), "at the start");
        assert!(line.contains(&Needle::new(b"world")), "at the end");
        assert!(!line.contains(&Needle::new(b"hello world!")), "a byte too long");
        assert!(!line.contains(&Needle::new(b"o  w")), "not across a changed gap");
        let accented = Line::new(&[b'a', 0xe9, b'b']).unwrap();
        assert!(accented.contains(&Needle::new(&[0xe9])));
        assert!(!accented.contains(&Needle::new(&[0xc9])), "only ASCII changes case");
    }

    /// A line and a text of the longest length the port keeps are kept whole, and the text
    /// past it is marked and empty (never searched).
    #[test]
    fn the_longest_line_and_text_are_kept_whole() {
        let line = Line::new(&[b'x'; LINE_BYTES_MAX]).unwrap();
        assert_eq!(line.bytes().len(), LINE_BYTES_MAX);
        let needle = Needle::new(&[b'X'; NEEDLE_BYTES_MAX]);
        assert!(!needle.too_long);
        assert!(line.contains(&needle));
        let long = Needle::new(&[b'x'; NEEDLE_BYTES_MAX + 1]);
        assert!(long.too_long && long.bytes().is_empty());
    }

    /// `EEMInGameChat::Execute` (004b78c7) replaces the buffer with the line whoever says it;
    /// the trigger pass's end empties it. The buffer is no ordinary state: a later line wins.
    #[test]
    fn the_buffer_holds_the_last_line_until_a_pass_clears_it() {
        use crate::world::tests::Fixture;
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        assert!(world.chat().bytes().is_empty());
        world.order_chat(1, Line::new(b"first").unwrap());
        world.order_chat(2, Line::new(b"second").unwrap());
        assert_eq!(world.chat().bytes(), b"second", "the last line replaces");
        world.clear_chat();
        assert!(world.chat().bytes().is_empty());
        assert_eq!(Line::default(), Line::EMPTY);
    }
}
