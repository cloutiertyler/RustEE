//! DirectMusic segments (`.sgt`) and bands. Each of the game's eight songs is one segment that
//! holds no notes: a style track naming the style (`.sty`) to compose from, and the tracks that
//! drive it: tempo, time signature, chord (one, at the start), groove command (one, at groove
//! level 1) and band (the instruments of sixteen performance channels, from the song's `.dls`).
//! `notes/sound.md` 7.4 lists the layouts read here.

use crate::riff::{Chunk, file, i32_at, records, u16_at, u32_at};

/// Errors reading a segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentError {
    NotSegment,
    /// A segment without a header, a style, a tempo or a band.
    Missing,
}

/// DirectMusic's music time: ticks per quarter note (`DMUS_PPQ`).
pub const TICKS_PER_QUARTER: u32 = 768;
/// Performance channels a band sets at most here.
pub const CHANNELS: usize = 32;

/// A time signature: beats per measure, the beat's note value (4 a quarter) and grid divisions
/// of a beat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeSignature {
    pub beats: u8,
    pub beat: u8,
    pub grids: u16,
}

impl TimeSignature {
    /// Reads the four bytes of `DMUS_IO_TIMESIG`; `None` for a zero field.
    pub fn parse(bytes: &[u8]) -> Option<TimeSignature> {
        let made = TimeSignature {
            beats: *bytes.first()?,
            beat: *bytes.get(1)?,
            grids: u16_at(bytes, 2)?,
        };
        let valid = made.beats > 0 && made.grids > 0 && made.beat > 0 && made.beat <= 64;
        assert!(!valid || made.beat_ticks() > 0, "a beat lasts");
        assert!(made.beat <= 64 || !valid, "a note value");
        valid.then_some(made)
    }

    /// A beat's length in ticks.
    pub fn beat_ticks(&self) -> u32 {
        assert!(self.beat > 0, "a note value");
        let ticks = TICKS_PER_QUARTER * 4 / u32::from(self.beat);
        assert!(ticks > 0, "a beat lasts");
        ticks
    }

    /// A measure's length in ticks.
    pub fn measure_ticks(&self) -> u32 {
        let ticks = self.beat_ticks() * u32::from(self.beats);
        assert!(self.beats > 0, "a measure has beats");
        assert!(ticks >= self.beat_ticks(), "a beat at least");
        ticks
    }

    /// The tick a grid position and offset fall on (a negative result is before the start).
    pub fn at(&self, grid: u32, offset: i16) -> i64 {
        let grids = u32::from(self.grids);
        assert!(grids > 0, "a beat has grids");
        let beat = self.beat_ticks();
        let ticks = i64::from(grid / grids) * i64::from(beat)
            + i64::from(grid % grids) * i64::from(beat / grids)
            + i64::from(offset);
        assert!(ticks >= i64::from(i16::MIN), "an offset back at most a short");
        ticks
    }
}

/// A chord and its scale (`DMUS_IO_SUBCHORD`): patterns are bit sets of semitones above the
/// root, over two octaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    pub pattern: u32,
    pub scale: u32,
    pub root: u8,
    pub scale_root: u8,
}

/// C major's two octaves, when a segment names no scale.
pub const MAJOR_SCALE: u32 = 0x00ab_5ab5;

/// One band entry (`DMUS_IO_INSTRUMENT`): the channel it sets and what it sets there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instrument {
    pub channel: u32,
    /// The patch, when the entry sets one (`DMUS_IO_INST_PATCH`).
    pub patch: Option<u32>,
    /// Whether the patch comes from the collection the entry references (else the General
    /// MIDI set, the system's own).
    pub referenced: bool,
    pub pan: Option<u8>,
    pub volume: Option<u8>,
    pub transpose: i16,
}

/// A band (`DMBD`): its instrument entries and the collection file they reference.
#[derive(Clone, Copy, Debug)]
pub struct Band<'a> {
    list: Chunk<'a>,
}

const PATCH: u32 = 1;
const PAN: u32 = 1 << 5;
const VOLUME: u32 = 1 << 6;
const TRANSPOSE: u32 = 1 << 7;

impl<'a> Band<'a> {
    /// The band inside a `DMBD` chunk.
    pub fn parse(band: Chunk<'a>) -> Option<Band<'a>> {
        let list = band.list(b"lbil")?;
        assert!(band.is_list(b"DMBD"), "a band");
        assert!(list.is_list(b"lbil"), "its instrument list");
        Some(Band { list })
    }

    /// The instrument entries in order.
    pub fn instruments(&self) -> impl Iterator<Item = Instrument> + 'a {
        assert!(self.list.is_list(b"lbil"), "the instrument list");
        let walk = self.list.children().filter(|c| c.is_list(b"lbin"));
        walk.take(CHANNELS * 4).filter_map(|entry| {
            let body = entry.find(b"bins")?.body;
            let (patch, channel, flags) = (u32_at(body, 0)?, u32_at(body, 24)?, u32_at(body, 28)?);
            let transpose = u16_at(body, 34).map_or(0, |t| i16::from_le_bytes(t.to_le_bytes()));
            Some(Instrument {
                channel,
                patch: (flags & PATCH != 0).then_some(patch),
                referenced: entry.list(b"DMRF").is_some(),
                pan: (flags & PAN != 0).then(|| body.get(32).copied()).flatten(),
                volume: (flags & VOLUME != 0).then(|| body.get(33).copied()).flatten(),
                transpose: if flags & TRANSPOSE != 0 { transpose } else { 0 },
            })
        })
    }

    /// The first collection file an entry references, as its UTF-16 bytes.
    pub fn collection(&self) -> Option<&'a [u8]> {
        assert!(self.list.is_list(b"lbil"), "the instrument list");
        let found =
            self.list.children().filter(|c| c.is_list(b"lbin")).find_map(|entry| {
                entry.list(b"DMRF").and_then(|r| r.find(b"file")).map(|f| f.body)
            });
        assert!(found.is_none_or(|f| !f.is_empty()), "a named file");
        found
    }
}

/// A segment over its file's bytes.
#[derive(Clone, Copy, Debug)]
pub struct Segment<'a> {
    /// The segment's length in ticks; it starts over at its end.
    pub length: u32,
    /// Quarter notes per minute.
    pub tempo: f64,
    pub time_signature: TimeSignature,
    pub chord: Chord,
    /// The groove level of the command track's first command.
    pub groove: u8,
    /// The style track's file name, UTF-16.
    pub style: &'a [u8],
    pub band: Band<'a>,
}

/// Tracks a segment walks at most.
const TRACKS_MAX: usize = 64;

impl<'a> Segment<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Segment<'a>, SegmentError> {
        let outer = file(bytes, b"DMSG").ok_or(SegmentError::NotSegment)?;
        let header = outer.find(b"segh").ok_or(SegmentError::Missing)?;
        let length = u32_at(header.body, 4).ok_or(SegmentError::Missing)?;
        let tracks = outer.list(b"trkl").ok_or(SegmentError::Missing)?;
        let (mut tempo, mut time_signature, mut chord, mut groove, mut style, mut band) =
            (None, None, None, 1u8, None, None);
        for track in tracks.children().filter(|t| t.is_list(b"DMTK")).take(TRACKS_MAX) {
            if let Some(t) = track.find(b"tetr") {
                tempo = tempo.or_else(|| first_tempo(t.body));
            } else if let Some(t) = track.find(b"tims") {
                let first = records(t.body, 8).and_then(|(_, r)| TimeSignature::parse(r.get(4..)?));
                time_signature = time_signature.or(first);
            } else if let Some(t) = track.find(b"cmnd") {
                let level = records(t.body, 12).and_then(|(_, r)| r.get(8).copied());
                groove = level.unwrap_or(groove);
            } else if let Some(t) = track.list(b"cord") {
                chord = chord.or_else(|| first_chord(t));
            } else if let Some(t) = track.list(b"sttr") {
                let reference = t.list(b"strf").and_then(|s| s.list(b"DMRF"));
                style = style.or_else(|| reference.and_then(|r| r.find(b"file")).map(|f| f.body));
            } else if let Some(t) = track.list(b"DMBT") {
                let entries = t.list(b"lbdl").and_then(|l| l.list(b"lbnd"));
                let found = entries.and_then(|e| e.list(b"DMBD")).and_then(Band::parse);
                band = band.or(found);
            }
        }
        let segment = Segment {
            length,
            tempo: tempo.ok_or(SegmentError::Missing)?,
            time_signature: time_signature.unwrap_or(TimeSignature { beats: 4, beat: 4, grids: 4 }),
            chord: chord.unwrap_or(Chord {
                pattern: 0x91,
                scale: MAJOR_SCALE,
                root: 12,
                scale_root: 0,
            }),
            groove,
            style: style.ok_or(SegmentError::Missing)?,
            band: band.ok_or(SegmentError::Missing)?,
        };
        if !(segment.tempo > 0.0 && segment.tempo < 1000.0) || segment.length == 0 {
            return Err(SegmentError::Missing);
        }
        assert!(segment.tempo > 0.0, "a tempo that moves");
        assert!(segment.length > 0, "a segment lasts");
        Ok(segment)
    }
}

/// The first tempo of a tempo track (`DMUS_IO_TEMPO_ITEM`: a time, padding, a double).
fn first_tempo(body: &[u8]) -> Option<f64> {
    let (_, items) = records(body, 16)?;
    let bits = u64::from(u32_at(items, 8)?) | u64::from(u32_at(items, 12)?) << 32;
    let tempo = f64::from_bits(bits);
    assert!(items.len() >= 16, "a whole item");
    assert!(body.len() >= 20, "a size and an item");
    Some(tempo)
}

/// The chord track's first chord, its first subchord (the one for every level the game's
/// patterns ask for).
fn first_chord(track: Chunk<'_>) -> Option<Chord> {
    let body = track.find(b"crdb")?.body;
    let size = u32_at(body, 0)? as usize;
    let at = 4 + size;
    let (count, sub) = (u32_at(body, at)?, u32_at(body, at + 4)? as usize);
    if count == 0 || sub < 18 {
        return None;
    }
    let first = at + 8;
    let chord = Chord {
        pattern: u32_at(body, first)?,
        scale: u32_at(body, first + 4)?,
        root: *body.get(first + 16)?,
        scale_root: *body.get(first + 17)?,
    };
    assert!(sub >= 18, "a subchord holds its roots");
    assert!(i32_at(body, first).is_some(), "read inside the chunk");
    Some(chord)
}
