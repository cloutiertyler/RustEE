//! Bink movies (`.bik`), RAD Game Tools' format, which the game plays for its logos, its intro
//! and the briefings' movies (`notes/movies.md`). Written from the format's public description
//! (the container's layout, the codecs' outline) and from what the game's own player asks of the
//! library (`DX7Movie::PlayBink` in the display plug-ins); the constant tables are binkw32.dll's,
//! checked against the user's copy. Decoded frames were compared with an installed decoder,
//! used only as a test oracle.
//!
//! A file is a 44-byte header, then for each audio track a description, then an index of frame
//! offsets, then the frames. Little-endian throughout:
//!
//! | Offset | Size | Field |
//! | --- | --- | --- |
//! | 0 | 4 | `BIK` and the revision letter (the game's three are `i`) |
//! | 4 | 4 | file size less 8 |
//! | 8 | 4 | frames |
//! | 12 | 4 | the largest frame's size |
//! | 16 | 4 | frames again |
//! | 20 | 4 | width |
//! | 24 | 4 | height |
//! | 28 | 4 | frame rate numerator |
//! | 32 | 4 | frame rate denominator |
//! | 36 | 4 | video flags (bit 20 an alpha plane; bits 28 to 31 scaling) |
//! | 40 | 4 | audio tracks |
//!
//! Each audio track then has 4 bytes (2 unknown, then a channel count), its sample rate and
//! flags (2 bytes each: 0x2000 stereo, 0x1000 the DCT codec rather than the real FFT one), and
//! a 4-byte id, each group in track order. The index holds frames + 1 offsets, the last the
//! file's end; bit 0 marks a key frame. A frame holds, for each audio track, a 4-byte length and
//! that many bytes of audio packet (none when the length is 0), then the video packet.
//!
//! The crate is `no_std` and never allocates: the movie borrows the file's bytes, and the
//! decoders keep fixed-capacity state the caller boxes.
//!
//! # Modules
//!
//! The crate root reads the container ([`Movie`]).
//!
//! - `bits`: the bit reader, lowest bit first.
//! - `tables`: the format's constant tables, as binkw32.dll holds them.
//! - `video`: the video codec, into planes of luma and chroma.
//! - `video::blocks`: the eight-by-eight blocks: copies, fills, patterns, runs, the DCT, residues.
//! - `audio`: the audio codec (the real FFT variant), into interleaved 16-bit samples.
//! - `color`: the planes as 32-bit pixels.

#![no_std]

pub mod audio;
pub mod bits;
pub mod color;
pub mod tables;
pub mod video;

/// The widest and tallest movie accepted (the game's are 640 by 480).
pub const WIDTH_MAX: u32 = 1024;
pub const HEIGHT_MAX: u32 = 768;
/// The most audio tracks accepted (the game's have one).
pub const TRACKS_MAX: u32 = 4;
/// The most frames accepted: over nine hours at 30 a second.
pub const FRAMES_MAX: u32 = 1 << 20;

/// Bytes of the fixed header.
const HEADER_BYTES: u32 = 44;

const _: () = assert!(WIDTH_MAX % 16 == 0 && HEIGHT_MAX % 16 == 0);

/// Why a movie or one of its packets was not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not a Bink file: no `BIK` signature.
    NotBink,
    /// A revision, size or codec this reader does not take.
    Unsupported,
    /// The file or a packet ends early.
    Truncated,
    /// Data that cannot be right: offsets out of order, values out of range.
    Corrupt,
}

/// One audio track's description.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Track {
    /// Samples a second, per channel.
    pub rate: u32,
    /// Two channels, interleaved.
    pub stereo: bool,
    /// The DCT codec rather than the real FFT one.
    pub dct: bool,
    pub id: u32,
}

/// A movie's header and frame index, borrowing the file's bytes.
#[derive(Clone, Debug)]
pub struct Movie<'a> {
    bytes: &'a [u8],
    /// The revision letter: `b` to `i`.
    pub revision: u8,
    pub frames: u32,
    pub width: u32,
    pub height: u32,
    /// Frames a second as a fraction.
    pub rate_numerator: u32,
    pub rate_denominator: u32,
    pub video_flags: u32,
    tracks: [Option<Track>; TRACKS_MAX as usize],
    /// Where the frame index starts.
    index: u32,
}

/// One frame's packets.
#[derive(Clone, Copy, Debug)]
pub struct Frame<'a> {
    pub key: bool,
    /// Each track's audio packet, `None` where the frame has none.
    pub audio: [Option<&'a [u8]>; TRACKS_MAX as usize],
    pub video: &'a [u8],
}

fn u32_at(bytes: &[u8], at: u32) -> Result<u32, Error> {
    assert!(bytes.len() < 1 << 31, "parse refuses files of 2 GB");
    assert!(at < u32::MAX - 4, "an offset inside such a file");
    let start = at as usize;
    let word = bytes.get(start..start + 4).ok_or(Error::Truncated)?;
    Ok(u32::from_le_bytes([word[0], word[1], word[2], word[3]]))
}

impl<'a> Movie<'a> {
    /// Reads the header, the tracks and checks the index.
    pub fn parse(bytes: &'a [u8]) -> Result<Movie<'a>, Error> {
        if bytes.len() < HEADER_BYTES as usize || &bytes[0..3] != b"BIK" {
            return Err(Error::NotBink);
        }
        if bytes.len() >= 1 << 31 {
            return Err(Error::Unsupported);
        }
        let revision = bytes[3];
        let frames = u32_at(bytes, 8)?;
        let width = u32_at(bytes, 20)?;
        let height = u32_at(bytes, 24)?;
        let track_count = u32_at(bytes, 40)?;
        // Revision `b` codes differently and the alpha plane is not read.
        if !(b'c'..=b'i').contains(&revision) || u32_at(bytes, 36)? & (1 << 20) != 0 {
            return Err(Error::Unsupported);
        }
        if frames == 0 || frames > FRAMES_MAX || track_count > TRACKS_MAX {
            return Err(Error::Unsupported);
        }
        if width == 0 || height == 0 || width > WIDTH_MAX || height > HEIGHT_MAX {
            return Err(Error::Unsupported);
        }
        let mut tracks = [None; TRACKS_MAX as usize];
        let groups = HEADER_BYTES + 4 * track_count;
        for (index, slot) in (0..track_count).zip(tracks.iter_mut()) {
            let at = index * 4;
            let rate_and_flags = u32_at(bytes, groups + at)?;
            let flags = rate_and_flags >> 16;
            *slot = Some(Track {
                rate: rate_and_flags & 0xffff,
                stereo: flags & 0x2000 != 0,
                dct: flags & 0x1000 != 0,
                id: u32_at(bytes, groups + 4 * track_count + at)?,
            });
        }
        let movie = Movie {
            bytes,
            revision,
            frames,
            width,
            height,
            rate_numerator: u32_at(bytes, 28)?,
            rate_denominator: u32_at(bytes, 32)?,
            video_flags: u32_at(bytes, 36)?,
            tracks,
            index: HEADER_BYTES + 12 * track_count,
        };
        if movie.rate_numerator == 0 || movie.rate_denominator == 0 {
            return Err(Error::Corrupt);
        }
        // The index is read whole once, so each frame's bounds are trusted after.
        let mut previous = movie.index + 4 * (frames + 1);
        for frame in 0..=frames {
            let offset = u32_at(bytes, movie.index + 4 * frame)? & !1;
            if offset < previous || offset as usize > bytes.len() {
                return Err(Error::Corrupt);
            }
            previous = offset;
        }
        assert!(movie.tracks().count() == track_count as usize);
        assert!(movie.index >= HEADER_BYTES && previous as usize <= bytes.len());
        Ok(movie)
    }

    /// The audio tracks, in order.
    pub fn tracks(&self) -> impl Iterator<Item = Track> + '_ {
        let first_empty = self.tracks.iter().position(Option::is_none).unwrap_or(self.tracks.len());
        assert!(
            self.tracks[first_empty..].iter().all(Option::is_none),
            "tracks fill from the first"
        );
        self.tracks.iter().flatten().copied()
    }

    /// Frame `number`'s packets.
    pub fn frame(&self, number: u32) -> Result<Frame<'a>, Error> {
        assert!(number < self.frames, "a frame of the movie");
        let first = u32_at(self.bytes, self.index + 4 * number)?;
        let end = u32_at(self.bytes, self.index + 4 * number + 4)? & !1;
        let start = first & !1;
        assert!(start <= end && end as usize <= self.bytes.len(), "checked by parse");
        let mut at = start;
        let mut audio = [None; TRACKS_MAX as usize];
        for slot in audio.iter_mut().take(self.tracks().count()) {
            let length = u32_at(self.bytes, at)?;
            let body = at + 4;
            if length > end - body {
                return Err(Error::Corrupt);
            }
            if length > 4 {
                *slot = Some(&self.bytes[body as usize..(body + length) as usize]);
            }
            at = body + length;
        }
        let video = &self.bytes[at as usize..end as usize];
        Ok(Frame { key: first & 1 != 0, audio, video })
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// A one-frame movie with one stereo track, built by hand.
    fn tiny() -> std::vec::Vec<u8> {
        let mut file = std::vec::Vec::new();
        let words: [u32; 11] = [0, 0, 1, 64, 1, 32, 16, 30, 1, 0, 1];
        file.extend_from_slice(b"BIKi");
        for word in &words[1..] {
            file.extend_from_slice(&word.to_le_bytes());
        }
        file.extend_from_slice(&[0, 0, 2, 0]);
        file.extend_from_slice(&(44_100u32 | 0x2000 << 16).to_le_bytes());
        file.extend_from_slice(&7u32.to_le_bytes());
        let frame = u32::try_from(file.len()).expect("a small file") + 8;
        file.extend_from_slice(&(frame | 1).to_le_bytes());
        file.extend_from_slice(&(frame + 14).to_le_bytes());
        file.extend_from_slice(&6u32.to_le_bytes());
        file.extend_from_slice(&[1, 2, 3, 4, 5, 6, 9, 9, 9, 9]);
        file
    }

    /// The header, the track and the frame's packets come out where the layout puts them.
    #[test]
    fn a_movie_reads_its_layout() {
        let file = tiny();
        let movie = Movie::parse(&file).expect("a valid movie");
        assert_eq!((movie.width, movie.height, movie.frames), (32, 16, 1));
        let track = movie.tracks().next().expect("one track");
        assert_eq!((track.rate, track.stereo, track.dct, track.id), (44_100, true, false, 7));
        let frame = movie.frame(0).expect("the frame");
        assert!(frame.key);
        assert_eq!(frame.audio[0], Some(&[1, 2, 3, 4, 5, 6][..]));
        assert_eq!(frame.video, &[9, 9, 9, 9]);
    }

    /// Damage is refused, never a panic: offsets backwards, a length past the frame.
    #[test]
    fn damage_is_refused() {
        let file = tiny();
        assert_eq!(Movie::parse(&file[..40]).err(), Some(Error::NotBink));
        let mut backwards = file.clone();
        backwards[60] = 0;
        assert_eq!(Movie::parse(&backwards).err(), Some(Error::Corrupt));
        let mut long = file.clone();
        long[64] = 200;
        let movie = Movie::parse(&long).expect("the index is whole");
        assert_eq!(movie.frame(0).err(), Some(Error::Corrupt));
    }
}
