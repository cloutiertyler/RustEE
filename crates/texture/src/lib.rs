//! Textures: the game's `.sst` containers and plain `.tga` images (`Data\Textures`).
//!
//! An `.sst` holds one or more frames (animated textures), each with its mip levels, every
//! level an uncompressed TGA. Little-endian throughout:
//!
//! | Offset | Size | Field |
//! | --- | --- | --- |
//! | 0 | 1 | 0 |
//! | 1 | 1 | mip levels per frame (1 to 8) |
//! | 2 | 4 | frames |
//! | 6 | 4 | width of the top level |
//! | 10 | 4 | height of the top level |
//!
//! Then, for each frame and each of its levels in order (level `m` is the top size halved `m`
//! times, at least 1), a byte that is 0 and a TGA: an 18-byte header with no image id and no
//! color map, type 2 (true color), the level's size, 24 bits (BGR) or 32 bits with 8 of alpha
//! (BGRA), then the pixels, rows from the bottom up. This layout fits all 2,095 files in the
//! install exactly. A `.tga` is one such TGA, possibly followed by the 26-byte TGA 2.0 footer.
//!
//! The crate is `no_std` and never allocates: images borrow the file's bytes.
//!
//! # Modules
//!
//! The crate root reads `.sst` containers ([`Sst`]) and `.tga` images ([`parse_tga`]).
//!
//! - `jpeg`: JPEG pictures as the engine's library decodes them (the campaigns' backgrounds),
//!   into caller-provided coefficients and pixels.
//! - `jpeg_writer`: a baseline JPEG writer, for the game's pictures (F9).
//! - `png`: PNG pictures (the WON lobby's skins and icons), inflated into caller-provided rows
//!   and pixels.

#![no_std]

pub mod jpeg;
pub mod jpeg_writer;
pub mod png;

/// The largest side accepted; the install's largest is 256.
pub const SIDE_MAX: u32 = 2048;
/// The most mip levels and frames accepted.
pub const LEVEL_COUNT_MAX: u32 = 12;
pub const FRAME_COUNT_MAX: u32 = 256;
const SST_HEADER_BYTES: u32 = 14;
const TGA_HEADER_BYTES: u32 = 18;
const TGA_FOOTER_BYTES: u32 = 26;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The file ends inside a header or an image.
    Truncated,
    /// A field outside what the game writes: not true color, a color map, an image id, a
    /// depth other than 24 or 32, a size beyond [`SIDE_MAX`], too many frames or levels.
    Unsupported,
    /// A level's size is not the top level's halved.
    WrongSize,
    /// Bytes follow the last image (other than a TGA footer).
    Trailing,
}

/// One image: its size, its depth (3 or 4 bytes per pixel) and its pixels as stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Image<'a> {
    pub width: u32,
    pub height: u32,
    pub bytes_per_pixel: u32,
    /// Rows from the bottom up, each pixel BGR or BGRA.
    pub pixels: &'a [u8],
}

impl Image<'_> {
    /// The pixel at `(x, y)`, `y` counted from the top, as RGBA (opaque when there is no alpha).
    pub fn rgba(&self, x: u32, y: u32) -> [u8; 4] {
        assert!(x < self.width && y < self.height);
        let row = self.height - 1 - y;
        let at = index((row * self.width + x) * self.bytes_per_pixel);
        let pixel = &self.pixels[at..at + index(self.bytes_per_pixel)];
        let alpha = if self.bytes_per_pixel == 4 { pixel[3] } else { 255 };
        assert!(matches!(self.bytes_per_pixel, 3 | 4));
        [pixel[2], pixel[1], pixel[0], alpha]
    }
}

/// An `.sst` container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sst<'a> {
    pub levels: u32,
    pub frames: u32,
    pub width: u32,
    pub height: u32,
    bytes: &'a [u8],
}

impl<'a> Sst<'a> {
    /// Checks the whole file: every image's header and size, and that nothing follows.
    pub fn parse(bytes: &'a [u8]) -> Result<Sst<'a>, Error> {
        if bytes.len() < index(SST_HEADER_BYTES) {
            return Err(Error::Truncated);
        }
        let levels = u32::from(bytes[1]);
        let (frames, width, height) = (word(bytes, 2)?, word(bytes, 6)?, word(bytes, 10)?);
        let sizes_ok = (1..=SIDE_MAX).contains(&width) && (1..=SIDE_MAX).contains(&height);
        let counts_ok =
            (1..=LEVEL_COUNT_MAX).contains(&levels) && (1..=FRAME_COUNT_MAX).contains(&frames);
        if bytes[0] != 0 || !sizes_ok || !counts_ok {
            return Err(Error::Unsupported);
        }
        let sst = Sst { levels, frames, width, height, bytes };
        let mut offset = SST_HEADER_BYTES;
        for at in 0..frames * levels {
            let (image, end) = sst.image_at(offset, at % levels)?;
            assert!(image.width >= 1 && image.height >= 1);
            offset = end;
        }
        if index(offset) != bytes.len() {
            return Err(Error::Trailing);
        }
        assert!(offset > SST_HEADER_BYTES);
        Ok(sst)
    }

    /// Level `level` of frame `frame`.
    pub fn image(&self, frame: u32, level: u32) -> Image<'a> {
        assert!(frame < self.frames && level < self.levels);
        let mut offset = SST_HEADER_BYTES;
        for at in 0..frame * self.levels + level {
            offset = self.image_at(offset, at % self.levels).expect("parse checked it").1;
        }
        let (image, _) = self.image_at(offset, level).expect("parse checked it");
        assert_eq!(image.width, (self.width >> level).max(1));
        image
    }

    /// The image whose prefix byte is at `offset`, which must be level `level`, and the
    /// offset after it.
    fn image_at(&self, offset: u32, level: u32) -> Result<(Image<'a>, u32), Error> {
        let prefix = *self.bytes.get(index(offset)).ok_or(Error::Truncated)?;
        if prefix != 0 {
            return Err(Error::Unsupported);
        }
        let (image, end) = tga(self.bytes, offset + 1)?;
        let expected = ((self.width >> level).max(1), (self.height >> level).max(1));
        if (image.width, image.height) != expected {
            return Err(Error::WrongSize);
        }
        assert!(end > offset);
        assert!(level < self.levels, "a level of the container");
        Ok((image, end))
    }
}

/// A plain `.tga` file: one image, and optionally the TGA 2.0 footer.
pub fn parse_tga(bytes: &[u8]) -> Result<Image<'_>, Error> {
    let (image, end) = tga(bytes, 0)?;
    let rest = bytes.len() - index(end);
    if rest != 0 && rest != index(TGA_FOOTER_BYTES) {
        return Err(Error::Trailing);
    }
    assert!(index(end) <= bytes.len());
    assert!(image.width >= 1 && image.height >= 1);
    Ok(image)
}

/// The TGA at `offset` and the offset after its pixels.
fn tga(bytes: &[u8], offset: u32) -> Result<(Image<'_>, u32), Error> {
    let header_end = offset.checked_add(TGA_HEADER_BYTES).ok_or(Error::Truncated)?;
    let header = bytes.get(index(offset)..index(header_end)).ok_or(Error::Truncated)?;
    let half = |at: usize| u32::from(u16::from_le_bytes([header[at], header[at + 1]]));
    let (width, height, depth) = (half(12), half(14), header[16]);
    let alpha_bits = header[17] & 0x0f;
    let format_ok = header[0] == 0 && header[1] == 0 && header[2] == 2;
    let depth_ok = (depth == 24 && alpha_bits == 0) || (depth == 32 && alpha_bits == 8);
    let size_ok = (1..=SIDE_MAX).contains(&width) && (1..=SIDE_MAX).contains(&height);
    // Bit 5 would put the first row at the top; the game's images all start at the bottom.
    if !format_ok || !depth_ok || !size_ok || header[17] & 0x20 != 0 {
        return Err(Error::Unsupported);
    }
    let bytes_per_pixel = u32::from(depth) / 8;
    let end = header_end + width * height * bytes_per_pixel;
    let pixels = bytes.get(index(header_end)..index(end)).ok_or(Error::Truncated)?;
    assert_eq!(pixels.len(), index(width * height * bytes_per_pixel));
    assert!(matches!(bytes_per_pixel, 3 | 4));
    Ok((Image { width, height, bytes_per_pixel, pixels }, end))
}

fn word(bytes: &[u8], offset: u32) -> Result<u32, Error> {
    let field = bytes.get(index(offset)..index(offset + 4)).ok_or(Error::Truncated)?;
    assert!(index(offset) + 4 <= bytes.len());
    assert_eq!(field.len(), 4);
    Ok(u32::from_le_bytes([field[0], field[1], field[2], field[3]]))
}

pub(crate) fn index(value: u32) -> usize {
    const _: () = assert!(usize::BITS >= 32);
    let converted = usize::try_from(value).expect("usize holds u32");
    assert_eq!(u32::try_from(converted), Ok(value));
    converted
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    /// A TGA header for a `width × height` image of `depth` bits.
    fn header(width: u16, height: u16, depth: u8) -> [u8; 18] {
        let mut h = [0u8; 18];
        h[2] = 2;
        h[12..14].copy_from_slice(&width.to_le_bytes());
        h[14..16].copy_from_slice(&height.to_le_bytes());
        h[16] = depth;
        h[17] = if depth == 32 { 8 } else { 0 };
        h
    }

    /// A two-level, two-frame 2×2 container: levels halve, pixels read bottom-up as RGBA, and
    /// every truncation or extra byte is an error.
    #[test]
    fn reads_frames_and_levels() {
        let mut file = Vec::from([0u8, 2, 2, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0]);
        for frame in 0..2u8 {
            file.push(0);
            file.extend_from_slice(&header(2, 2, 32));
            // Bottom row first: (0,1) (1,1), then (0,0) (1,0); BGRA.
            for pixel in 0..4u8 {
                file.extend_from_slice(&[pixel, frame, 0, 200]);
            }
            file.push(0);
            file.extend_from_slice(&header(1, 1, 24));
            file.extend_from_slice(&[9, 8, 7]);
        }
        let sst = Sst::parse(&file).unwrap();
        assert_eq!((sst.frames, sst.levels, sst.width, sst.height), (2, 2, 2, 2));
        let top = sst.image(1, 0);
        assert_eq!(top.rgba(0, 0), [0, 1, 2, 200], "the top-left pixel is stored third");
        assert_eq!(top.rgba(1, 1), [0, 1, 1, 200]);
        assert_eq!(sst.image(0, 1).rgba(0, 0), [7, 8, 9, 255]);
        for cut in 0..file.len() {
            assert!(Sst::parse(&file[..cut]).is_err(), "{cut}");
        }
        file.push(0);
        assert_eq!(Sst::parse(&file), Err(Error::Trailing));
    }

    /// A plain TGA with and without its footer; anything else after it is an error.
    #[test]
    fn reads_plain_tga() {
        let mut file = Vec::from(header(1, 1, 24));
        file.extend_from_slice(&[1, 2, 3]);
        assert_eq!(parse_tga(&file).unwrap().rgba(0, 0), [3, 2, 1, 255]);
        file.extend_from_slice(&[0; 26]);
        assert!(parse_tga(&file).is_ok());
        file.push(0);
        assert_eq!(parse_tga(&file), Err(Error::Trailing));
    }
}
