//! DirectMusic styles (`.sty`): the music itself, written as patterns. A pattern has a groove
//! range (the levels it plays at), an embellishment (none for the groove patterns the songs
//! play), a length in measures and references to parts, each played on a performance channel.
//! A part holds notes and curves for up to 32 variations; a note's pitch is a music value
//! (octave, chord position, scale offset, accidental) mapped onto the chord as it plays, unless
//! its play mode is fixed, when the value is the MIDI key. `notes/sound.md` 7.4.

use crate::riff::{Chunk, file, records, u16_at, u32_at};
use crate::segment::TimeSignature;

/// Errors reading a style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleError {
    NotStyle,
    Missing,
}

/// The part references a pattern may hold that a performance follows.
pub const REFERENCES_MAX: usize = 24;
/// The size of a note record the game's styles write (`DMUS_IO_STYLENOTE` before DirectX 8).
pub const NOTE_BYTES: usize = 22;
/// The size of a curve record (`DMUS_IO_STYLECURVE`).
pub const CURVE_BYTES: usize = 28;

/// A play mode's bits (`DMUS_PLAYMODE_*`).
pub const PLAY_KEY_ROOT: u8 = 1;
pub const PLAY_CHORD_ROOT: u8 = 2;
pub const PLAY_SCALE_INTERVALS: u8 = 4;
pub const PLAY_CHORD_INTERVALS: u8 = 8;
/// A note's mode meaning "the part's".
pub const PLAY_PART: u8 = 16;

/// One pattern's header.
#[derive(Clone, Copy, Debug)]
pub struct Pattern<'a> {
    pub time_signature: TimeSignature,
    pub groove_low: u8,
    pub groove_high: u8,
    pub embellishment: u16,
    pub measures: u16,
    list: Chunk<'a>,
}

/// A pattern's reference to a part: which part, on which channel, and how its variation is
/// chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reference {
    pub part: [u8; 16],
    pub channel: u16,
    pub lock: u8,
    pub random: u8,
}

impl<'a> Pattern<'a> {
    /// The pattern's part references, in order.
    pub fn references(&self) -> impl Iterator<Item = Reference> + 'a {
        assert!(self.list.is_list(b"pttn"), "a pattern");
        assert!(self.measures > 0, "a parsed pattern lasts");
        let walk = self.list.children().filter(|c| c.is_list(b"pref"));
        walk.take(REFERENCES_MAX).filter_map(|r| {
            let body = r.find(b"prfc")?.body;
            let part: [u8; 16] = body.get(..16)?.try_into().ok()?;
            Some(Reference {
                part,
                channel: u16_at(body, 16)?,
                lock: *body.get(18)?,
                random: *body.get(21)?,
            })
        })
    }

    /// The pattern's length in ticks.
    pub fn ticks(&self) -> u32 {
        let ticks = self.time_signature.measure_ticks() * u32::from(self.measures);
        assert!(self.measures > 0, "a pattern lasts");
        assert!(ticks > 0, "in ticks too");
        ticks
    }
}

/// A part: its time signature, how many of its variations are valid, its play mode and its
/// notes and curves (whole records).
#[derive(Clone, Copy, Debug)]
pub struct Part<'a> {
    pub time_signature: TimeSignature,
    pub variations: u8,
    pub play_mode: u8,
    pub notes: &'a [u8],
    pub note_bytes: usize,
    pub curves: &'a [u8],
    pub curve_bytes: usize,
}

/// A note of a part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Note {
    pub grid: u32,
    pub variations: u32,
    pub duration: u32,
    pub offset: i16,
    pub value: u16,
    pub velocity: u8,
    pub time_range: u8,
    pub duration_range: u8,
    pub velocity_range: u8,
    pub play_mode: u8,
}

/// A curve of a part: a controller (or pitch bend) moving from one value to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Curve {
    pub grid: u32,
    pub variations: u32,
    pub duration: u32,
    pub offset: i16,
    pub start: i16,
    pub end: i16,
    /// `DMUS_CURVET_*`: 3 pitch bend, 4 controller, 5 and 6 aftertouch.
    pub kind: u8,
    /// `DMUS_CURVES_*`: 0 linear, 1 instant, 2 exponential, 3 logarithmic, 4 sine.
    pub shape: u8,
    pub controller: u8,
}

fn i16_at(bytes: &[u8], at: usize) -> i16 {
    let value = u16_at(bytes, at).unwrap_or(0);
    assert!(at + 2 <= bytes.len() || value == 0, "inside or nothing");
    assert!(u16::from_le_bytes(value.to_le_bytes()) == value, "the same bits");
    i16::from_le_bytes(value.to_le_bytes())
}

impl Part<'_> {
    pub fn note_count(&self) -> u32 {
        assert!(self.note_bytes >= NOTE_BYTES, "a record holds a note");
        assert_eq!(self.notes.len() % self.note_bytes, 0, "whole records");
        u32::try_from(self.notes.len() / self.note_bytes).unwrap_or(0)
    }

    pub fn curve_count(&self) -> u32 {
        assert!(self.curve_bytes >= CURVE_BYTES, "a record holds a curve");
        assert_eq!(self.curves.len() % self.curve_bytes, 0, "whole records");
        u32::try_from(self.curves.len() / self.curve_bytes).unwrap_or(0)
    }

    /// Note `n` (below [`Part::note_count`]).
    pub fn note(&self, n: u32) -> Note {
        assert!(n < self.note_count(), "a note of the part");
        let r = &self.notes[n as usize * self.note_bytes..][..NOTE_BYTES];
        let word = |at: usize| u32_at(r, at).unwrap_or(0);
        let note = Note {
            grid: word(0),
            variations: word(4),
            duration: word(8),
            offset: i16_at(r, 12),
            value: u16_at(r, 14).unwrap_or(0),
            velocity: r[16],
            time_range: r[17],
            duration_range: r[18],
            velocity_range: r[19],
            play_mode: r[21],
        };
        assert_eq!(r.len(), NOTE_BYTES, "one record");
        note
    }

    /// Curve `n` (below [`Part::curve_count`]).
    pub fn curve(&self, n: u32) -> Curve {
        assert!(n < self.curve_count(), "a curve of the part");
        let r = &self.curves[n as usize * self.curve_bytes..][..CURVE_BYTES];
        let word = |at: usize| u32_at(r, at).unwrap_or(0);
        let curve = Curve {
            grid: word(0),
            variations: word(4),
            duration: word(8),
            offset: i16_at(r, 16),
            start: i16_at(r, 18),
            end: i16_at(r, 20),
            kind: r[24],
            shape: r[25],
            controller: r[26],
        };
        assert_eq!(r.len(), CURVE_BYTES, "one record");
        curve
    }
}

/// Children a style walks at most (parts and patterns together).
const CHILDREN_MAX: usize = 1 << 13;

/// A style over its file's bytes.
#[derive(Clone, Copy, Debug)]
pub struct Style<'a> {
    pub time_signature: TimeSignature,
    pub tempo: f64,
    outer: Chunk<'a>,
}

impl<'a> Style<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Style<'a>, StyleError> {
        let outer = file(bytes, b"DMST").ok_or(StyleError::NotStyle)?;
        let header = outer.find(b"styh").ok_or(StyleError::Missing)?;
        let time_signature = TimeSignature::parse(header.body).ok_or(StyleError::Missing)?;
        let bits = u64::from(u32_at(header.body, 4).ok_or(StyleError::Missing)?)
            | u64::from(u32_at(header.body, 8).ok_or(StyleError::Missing)?) << 32;
        let style = Style { time_signature, tempo: f64::from_bits(bits), outer };
        assert!(style.outer.is_list(b"DMST"), "a style");
        assert!(style.time_signature.grids > 0, "a parsed signature");
        Ok(style)
    }

    /// The patterns, in file order, that parse.
    pub fn patterns(&self) -> impl Iterator<Item = Pattern<'a>> + 'a {
        assert!(self.outer.is_list(b"DMST"), "a style");
        let walk = self.outer.children().take(CHILDREN_MAX).filter(|c| c.is_list(b"pttn"));
        assert!(self.time_signature.grids > 0, "a parsed style");
        walk.filter_map(|list| {
            let h = list.find(b"ptnh")?.body;
            let pattern = Pattern {
                time_signature: TimeSignature::parse(h)?,
                groove_low: *h.get(4)?,
                groove_high: *h.get(5)?,
                embellishment: u16_at(h, 6)?,
                measures: u16_at(h, 8)?,
                list,
            };
            (pattern.measures > 0).then_some(pattern)
        })
    }

    /// Where `inner`, a slice of this style's bytes, starts within them, and its length.
    pub fn locate(&self, inner: &[u8]) -> (u32, u32) {
        let base = self.outer.body.as_ptr() as usize;
        let start = (inner.as_ptr() as usize).wrapping_sub(base);
        let inside = start <= self.outer.body.len() && start + inner.len() <= self.outer.body.len();
        assert!(inside || inner.is_empty(), "a slice of the style");
        let start = if inside { start } else { 0 };
        assert!(start + inner.len() <= self.outer.body.len() || inner.is_empty(), "inside");
        (u32::try_from(start).unwrap_or(0), u32::try_from(inner.len()).unwrap_or(0))
    }

    /// The bytes [`Style::locate`] found, or none when they are not inside.
    pub fn slice(&self, (start, length): (u32, u32)) -> &'a [u8] {
        let end = start as usize + length as usize;
        let found = self.outer.body.get(start as usize..end).unwrap_or(&[]);
        assert!(found.len() == length as usize || found.is_empty(), "the whole slice or none");
        assert!(end >= start as usize, "an ordered range");
        found
    }

    /// The part with id `id`.
    pub fn part(&self, id: &[u8; 16]) -> Option<Part<'a>> {
        assert!(self.outer.is_list(b"DMST"), "a style");
        let walk = self.outer.children().take(CHILDREN_MAX).filter(|c| c.is_list(b"part"));
        let found = walk
            .filter_map(|c| c.find(b"prth").map(|h| (c, h.body)))
            .find(|(_, h)| h.get(132..148) == Some(&id[..]));
        let (list, header) = found?;
        let time_signature = TimeSignature::parse(header)?;
        let mut variations = 0u8;
        for n in 0..32 {
            if u32_at(header, 4 + n * 4)? & 0x0fff_ffff == 0 {
                break;
            }
            variations += 1;
        }
        let notes = list.find(b"note").and_then(|n| records(n.body, NOTE_BYTES));
        let curves = list.find(b"crve").and_then(|c| records(c.body, CURVE_BYTES));
        let part = Part {
            time_signature,
            variations,
            play_mode: *header.get(150)?,
            notes: notes.map_or(&[][..], |n| n.1),
            note_bytes: notes.map_or(NOTE_BYTES, |n| n.0),
            curves: curves.map_or(&[][..], |c| c.1),
            curve_bytes: curves.map_or(CURVE_BYTES, |c| c.0),
        };
        assert!(part.variations <= 32, "32 variations at most");
        assert_eq!(part.notes.len() % part.note_bytes, 0, "whole notes");
        Some(part)
    }
}

/// A two-octave pattern's count of set bits.
fn ones(bits: u32) -> u32 {
    let count = bits.count_ones();
    assert!(count <= 32, "bits of a word");
    assert!(bits != 0 || count == 0, "none set, none counted");
    count
}

/// The semitone of the `position`th set bit of `pattern` (from bit `from`), counting on past the
/// last set bit a semitone per step.
fn nth_bit(pattern: u32, from: u32, position: u32) -> u32 {
    assert!(from < 32, "inside the word");
    assert!(position < 64, "a small position");
    let mut left = position;
    let mut semitone = from;
    // Every pattern has 24 bits that matter; past them, steps are semitones.
    for _ in 0..64 {
        let set = semitone < 32 && pattern >> semitone & 1 == 1;
        if set || semitone >= 24 {
            if left == 0 {
                return semitone;
            }
            left -= 1;
        }
        semitone += 1;
    }
    semitone
}

/// A scale over two octaves from its root: the lower octave repeated, rotated to the root.
fn scale_of(chord: &crate::segment::Chord) -> u32 {
    let scale = if chord.scale & 0xfff == 0 { crate::segment::MAJOR_SCALE } else { chord.scale };
    let octave = scale & 0xfff;
    let root = u32::from(chord.scale_root % 12);
    let rotated = ((octave << root) | (octave >> ((12 - root) % 12))) & 0xfff;
    let rotated = if root == 0 { octave } else { rotated };
    let two = rotated | rotated << 12;
    assert!(ones(two) == 2 * ones(rotated), "the octave twice");
    assert!(two >> 24 == 0, "two octaves");
    two
}

/// The MIDI key a music value plays over `chord` in play mode `mode` (`DMUS_PLAYMODE_*`), or
/// `None` when the mode maps nothing. The value's nibbles are, from the top: octave, chord
/// position, scale offset and accidental (signed). With chord intervals the note is the chord's
/// `position`th tone, moved up `offset` steps of the scale; with scale intervals alone it is
/// `2 × position + offset` steps of the scale from the root; then the accidental, the octave and
/// the root are added, the root an octave down when the mode plays from the chord root (a chord
/// root of 12 is middle octave's C).
pub fn key_of(value: u16, mode: u8, chord: &crate::segment::Chord) -> Option<u8> {
    if mode & (PLAY_CHORD_INTERVALS | PLAY_SCALE_INTERVALS) == 0 {
        return (mode == 0).then_some((value & 0x7f) as u8);
    }
    let octave = i32::from(value >> 12);
    let position = u32::from(value >> 8 & 0xf);
    let mut offset = u32::from(value >> 4 & 0xf);
    let mut accidental = i32::from(value & 0xf);
    if accidental > 8 {
        accidental -= 16;
    }
    let mut shift = 0i32;
    if offset >= 9 {
        // A scale offset past an octave's seven steps reads as one that far below.
        offset -= 9;
        shift -= 12;
    }
    let root = if mode & PLAY_CHORD_ROOT != 0 { i32::from(chord.root) } else { 0 };
    let scale = scale_of(chord);
    let pattern = if chord.pattern == 0 { 1 } else { chord.pattern };
    let base = root.rem_euclid(12);
    let semitone = if mode & PLAY_CHORD_INTERVALS != 0 && position < ones(pattern) {
        let tone = nth_bit(pattern, 0, position) + base.unsigned_abs();
        if offset == 0 { tone } else { nth_bit(scale, tone % 12, offset) + tone / 12 * 12 }
    } else if mode & PLAY_SCALE_INTERVALS != 0 {
        nth_bit(scale, base.unsigned_abs(), 2 * position + offset)
    } else {
        return None;
    };
    let down = if mode & PLAY_CHORD_ROOT != 0 { 12 } else { 0 };
    let key = octave * 12 + i32::try_from(semitone).ok()? + accidental + root - base + shift - down;
    assert!(octave < 16, "a nibble");
    assert!(position < 16, "a nibble");
    u8::try_from(key).ok().filter(|k| *k < 128)
}

/// Whether `bytes` is a style (for the tests' census).
pub fn is_style(bytes: &[u8]) -> bool {
    let found = file(bytes, b"DMST").is_some();
    assert!(!found || bytes.len() >= 12, "a header at least");
    assert!(bytes.len() < 1 << 31 || !found, "a file in memory");
    found
}

#[cfg(test)]
mod tests {
    use super::{PLAY_CHORD_INTERVALS, PLAY_CHORD_ROOT, PLAY_SCALE_INTERVALS, key_of};
    use crate::segment::{Chord, MAJOR_SCALE};

    /// Over C major seventh (root 0) in C major, "always play" maps octave 5's chord positions
    /// to C, E, G and B of the octave below middle C, a scale step above a chord tone to the
    /// scale's next note, and an accidental by a semitone; a fixed mode is the key itself.
    #[test]
    fn music_values_map_onto_the_chord() {
        let chord = Chord { pattern: 0x891, scale: MAJOR_SCALE, root: 0, scale_root: 0 };
        let always = PLAY_CHORD_ROOT | PLAY_SCALE_INTERVALS | PLAY_CHORD_INTERVALS;
        let keys: [u8; 4] = core::array::from_fn(|p| {
            key_of(0x5000 | (u16::try_from(p).unwrap()) << 8, always, &chord).unwrap()
        });
        assert_eq!(keys, [48, 52, 55, 59], "C E G B");
        assert_eq!(key_of(0x5110, always, &chord), Some(53), "E then a step: F");
        assert_eq!(key_of(0x5130, always, &chord), Some(57), "E then three steps: A");
        assert_eq!(key_of(0x500f, always, &chord), Some(47), "C flat");
        assert_eq!(key_of(0x6301, always, &chord), Some(72), "B sharp is the next C");
        assert_eq!(key_of(43, 0, &chord), Some(43), "fixed");
        let melodic = PLAY_CHORD_ROOT | PLAY_SCALE_INTERVALS;
        assert_eq!(key_of(0x5110, melodic, &chord), Some(53), "three steps up the scale: F");
        let triad = Chord { pattern: 0x91, ..chord };
        assert_eq!(key_of(0x5300, always, &triad), Some(59), "past the triad: six steps, B");
    }
}
