//! TrueType text for the interface (`notes/interface.md` 4): the original asks Windows for its
//! fonts by face name, so the port reads TrueType files itself and rasterizes their outlines.
//!
//! Written from the published TrueType format: the table directory, `head` (units per em, the
//! `loca` format), `maxp` (glyph count), `hhea` and `hmtx` (advances), `cmap` (format 4, Unicode
//! BMP), `loca` and `glyf` (simple glyphs, and composite glyphs whose parts are simple, placed
//! by offsets), and `hdmx` and `VDMX` (the whole-pixel advances and line heights the face has at
//! common sizes, which are what Windows spaces and stacks its text by). Hinting is not run. Outlines are flattened into lines and filled with exact area
//! coverage by the non-zero rule, into a caller's coverage buffer; nothing allocates.

use crate::hint::Look;
use crate::scan::{Dropouts, Shape};

/// Points and contours one glyph may have.
pub const POINTS_MAX: usize = 1024;
pub const CONTOURS_MAX: usize = 128;
/// Lines one flattened glyph may have.
pub const LINES_MAX: usize = 4096;
/// Segments a quadratic curve is flattened into.
const CURVE_STEPS: u32 = 8;
const _: () = assert!(POINTS_MAX <= u16::MAX as usize, "contour ends are u16 point indices");
const _: () = assert!(CONTOURS_MAX <= POINTS_MAX, "a contour has a point");
const _: () = assert!(CURVE_STEPS >= 1, "a curve is at least a line");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontError {
    Truncated,
    MissingTable,
    Unsupported,
}

/// A parsed TrueType font, borrowing its bytes.
#[derive(Clone, Copy, Debug)]
pub struct Font<'a> {
    bytes: &'a [u8],
    pub units_per_em: u16,
    glyphs: u16,
    long_loca: bool,
    loca: u32,
    glyf: u32,
    cmap: u32,
    hmtx: u32,
    /// The device metrics, `hdmx` and `VDMX`, 0 when the face has none.
    device_advances: u32,
    device_heights: u32,
    long_metrics: u16,
    pub ascender: i16,
    pub descender: i16,
}

pub(crate) fn u16_at(bytes: &[u8], at: u32) -> Result<u16, FontError> {
    let at = at as usize;
    let pair = bytes.get(at..at + 2).ok_or(FontError::Truncated)?;
    assert!(at + 2 <= bytes.len(), "read inside the font");
    let value = u16::from_be_bytes([pair[0], pair[1]]);
    assert_eq!(pair.len(), 2);
    Ok(value)
}

pub(crate) fn i16_at(bytes: &[u8], at: u32) -> Result<i16, FontError> {
    let value = u16_at(bytes, at)?;
    let signed = i16::from_be_bytes(value.to_be_bytes());
    assert_eq!(signed.to_be_bytes(), value.to_be_bytes(), "the same bits");
    Ok(signed)
}

pub(crate) fn u32_at(bytes: &[u8], at: u32) -> Result<u32, FontError> {
    let (high, low) = (u16_at(bytes, at)?, u16_at(bytes, at + 2)?);
    let value = u32::from(high) << 16 | u32::from(low);
    assert_eq!(value >> 16, u32::from(high));
    assert_eq!(value & 0xffff, u32::from(low));
    Ok(value)
}

/// The offset of table `tag` from the table directory, or `MissingTable`.
fn table(bytes: &[u8], tag: &[u8; 4]) -> Result<u32, FontError> {
    let count = u16_at(bytes, 4)?;
    for n in 0..u32::from(count) {
        let record = 12 + n * 16;
        let found = bytes.get(record as usize..record as usize + 4).ok_or(FontError::Truncated)?;
        if found == tag {
            let offset = u32_at(bytes, record + 8)?;
            assert!(found.len() == 4);
            return if (offset as usize) < bytes.len() {
                Ok(offset)
            } else {
                Err(FontError::Truncated)
            };
        }
    }
    Err(FontError::MissingTable)
}

impl<'a> Font<'a> {
    /// Reads the tables a font needs. Fonts without a Unicode BMP `cmap` (format 4) are
    /// unsupported.
    pub fn parse(bytes: &'a [u8]) -> Result<Font<'a>, FontError> {
        let head = table(bytes, b"head")?;
        let (maxp, hhea) = (table(bytes, b"maxp")?, table(bytes, b"hhea")?);
        let cmap_table = table(bytes, b"cmap")?;
        let font = Font {
            bytes,
            units_per_em: u16_at(bytes, head + 18)?,
            glyphs: u16_at(bytes, maxp + 4)?,
            long_loca: i16_at(bytes, head + 50)? == 1,
            loca: table(bytes, b"loca")?,
            glyf: table(bytes, b"glyf")?,
            cmap: unicode_subtable(bytes, cmap_table)?,
            hmtx: table(bytes, b"hmtx")?,
            device_advances: table(bytes, b"hdmx").unwrap_or(0),
            device_heights: table(bytes, b"VDMX").unwrap_or(0),
            long_metrics: u16_at(bytes, hhea + 34)?,
            ascender: i16_at(bytes, hhea + 4)?,
            descender: i16_at(bytes, hhea + 6)?,
        };
        if font.units_per_em == 0 || font.long_metrics == 0 || font.glyphs == 0 {
            return Err(FontError::Unsupported);
        }
        assert!(font.units_per_em > 0 && font.glyphs > 0);
        assert!(font.loca != font.glyf, "distinct tables");
        Ok(font)
    }

    /// The height above and below the baseline that Windows lays lines of the font out by: its
    /// `OS/2` table's `usWinAscent` and `usWinDescent`, which GDI's `tmAscent` and
    /// `tmDescent` scale, or the ascender and descender of a font without the table.
    pub fn windows_lines(&self) -> (u16, u16) {
        let own = (self.ascender.unsigned_abs(), self.descender.unsigned_abs());
        let found = table(self.bytes, b"OS/2").ok().and_then(|at| {
            let up = u16_at(self.bytes, at + 74).ok()?;
            Some((up, u16_at(self.bytes, at + 76).ok()?))
        });
        let lines = found.filter(|(up, _)| *up > 0).unwrap_or(own);
        assert!(lines.0 > 0 || own.0 == 0, "a line has a height");
        assert!(found.is_some() || lines == own, "the font's own");
        lines
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        assert!(!self.bytes.is_empty(), "a font has tables");
        assert!(u32::try_from(self.bytes.len()).is_ok(), "offsets are 32 bits");
        self.bytes
    }

    /// Where a table lies, cut to the font's bytes; none when the font lacks it.
    fn span(&self, tag: &[u8; 4]) -> Option<(u32, u32)> {
        let count = u32::from(u16_at(self.bytes, 4).ok()?);
        let record = (0..count).map(|n| 12 + n * 16).find(|record| {
            self.bytes.get(*record as usize..*record as usize + 4) == Some(tag.as_slice())
        })?;
        let at = u32_at(self.bytes, record + 8).ok()?;
        let end = u64::from(at) + u64::from(u32_at(self.bytes, record + 12).ok()?);
        let end = u32::try_from(end.min(self.bytes.len() as u64)).ok()?;
        assert!(end as usize <= self.bytes.len(), "inside the font");
        (at < end).then_some((at, end))
    }

    /// The font's program (`fpgm`) or its sizes' (`prep`), where it has one.
    pub(crate) fn program(&self, tag: &[u8; 4]) -> Option<crate::hint::Code> {
        let (at, end) = self.span(tag)?;
        assert!(at < end, "instructions");
        assert!(end as usize <= self.bytes.len(), "inside the font");
        Some(crate::hint::Code { at, end })
    }

    /// The control values (`cvt `) into `out`, in font units; returns how many.
    pub(crate) fn control_values(&self, out: &mut [i32]) -> Result<u32, FontError> {
        let Some((at, end)) = self.span(b"cvt ") else { return Ok(0) };
        let count = (end - at) / 2;
        if count as usize > out.len() {
            return Err(FontError::Unsupported);
        }
        for (n, value) in (0..count).zip(out.iter_mut()) {
            *value = i32::from(i16_at(self.bytes, at + n * 2)?);
        }
        assert!(count as usize <= out.len(), "room for them");
        Ok(count)
    }

    /// How Windows draws the font at `size` pixels per em when asked for smooth text (`gasp`):
    /// whether its instructions are run, and whether it is grey.
    pub fn smoothing(&self, size: u32) -> (bool, bool) {
        let behaviour = self.behaviour(size);
        (behaviour & 1 != 0, behaviour & 2 != 0)
    }

    /// The same for ClearType: whether its instructions are run, and whether it is smoothed
    /// down the page as well as across.
    pub fn clear_smoothing(&self, size: u32) -> (bool, bool) {
        let behaviour = self.behaviour(size);
        (behaviour & 5 != 0, behaviour & 8 != 0)
    }

    /// The `gasp` table's bits for `size`; a font without the table, or past its last range,
    /// is hinted and smoothed every way.
    fn behaviour(&self, size: u32) -> u16 {
        let every = 15;
        let Some((at, end)) = self.span(b"gasp") else { return every };
        let ranges = u16_at(self.bytes, at + 2).unwrap_or(0);
        for n in 0..u32::from(ranges) {
            let record = at + 4 + n * 4;
            let pair = (u16_at(self.bytes, record), u16_at(self.bytes, record + 2));
            let (Ok(largest), Ok(behaviour)) = pair else { break };
            assert!(record < end || ranges > 0, "a range of sizes");
            if size <= u32::from(largest) {
                return behaviour;
            }
        }
        assert!(at < end, "a table");
        every
    }

    /// The font's identity for caching what is drawn with it: where its bytes live.
    pub fn id(&self) -> u64 {
        let id = self.bytes.as_ptr() as usize as u64;
        assert!(id != 0, "bytes somewhere");
        assert!(!self.bytes.is_empty(), "a font has tables");
        id
    }

    /// What tells the font from others wherever its bytes lie: its checksum (`head`) and length.
    pub fn mark(&self) -> (u32, u64) {
        let checksum = self.span(b"head").and_then(|(at, _)| u32_at(self.bytes, at + 8).ok());
        assert!(!self.bytes.is_empty(), "a font has tables");
        (checksum.unwrap_or(0), self.bytes.len() as u64)
    }

    /// The glyph for character `c`, 0 (the missing glyph) when the font has none.
    pub fn glyph(&self, c: char) -> u16 {
        let code = u32::from(c);
        let found = if code > 0xffff { None } else { self.lookup(code) };
        let glyph = found.unwrap_or(0);
        assert!(glyph < self.glyphs || glyph == 0, "a glyph the font has");
        assert!(code <= 0xffff || glyph == 0, "only the BMP maps");
        glyph
    }

    /// Format 4: segments of codes, each mapped by a delta or through the glyph id array.
    fn lookup(&self, code: u32) -> Option<u16> {
        let (bytes, base) = (self.bytes, self.cmap);
        let segments = u32::from(u16_at(bytes, base + 6).ok()? / 2);
        let ends = base + 14;
        let starts = ends + segments * 2 + 2;
        let (deltas, ranges) = (starts + segments * 2, starts + segments * 4);
        assert!(ends < starts && starts <= deltas && deltas <= ranges, "the arrays in order");
        for s in 0..segments.min(8192) {
            let end = u32::from(u16_at(bytes, ends + s * 2).ok()?);
            if code > end {
                continue;
            }
            let start = u32::from(u16_at(bytes, starts + s * 2).ok()?);
            if code < start {
                return None;
            }
            let delta = u16_at(bytes, deltas + s * 2).ok()?;
            let range = u32::from(u16_at(bytes, ranges + s * 2).ok()?);
            let glyph = if range == 0 {
                u16::try_from(code).ok()?.wrapping_add(delta)
            } else {
                let at = ranges + s * 2 + range + (code - start) * 2;
                let raw = u16_at(bytes, at).ok()?;
                if raw == 0 { 0 } else { raw.wrapping_add(delta) }
            };
            assert!(start <= code && code <= end);
            return (glyph < self.glyphs).then_some(glyph);
        }
        None
    }

    /// Glyph `glyph`'s advance width in font units.
    pub fn advance(&self, glyph: u16) -> u16 {
        let metric = glyph.min(self.long_metrics - 1);
        assert!(metric < self.long_metrics, "a metric the table has");
        let advance = u16_at(self.bytes, self.hmtx + u32::from(metric) * 4).unwrap_or(0);
        assert!(self.long_metrics >= 1);
        advance
    }

    /// How many glyphs the font has.
    pub fn glyph_count(&self) -> u16 {
        assert!(self.glyphs > 0, "a font has glyphs");
        assert!(self.long_metrics > 0, "and metrics");
        self.glyphs
    }

    /// The size from which glyph `glyph`'s advance is the rounded one whatever its program does
    /// (`LTSH`), 255 in a font without the table.
    pub(crate) fn even_from(&self, glyph: u16) -> u8 {
        assert!(glyph < self.glyphs, "a glyph the font has");
        let Some((at, end)) = self.span(b"LTSH") else { return u8::MAX };
        let place = at + 4 + u32::from(glyph);
        let held = self.bytes.get(place as usize).copied().filter(|_| place < end);
        assert!(at < end, "a table");
        held.unwrap_or(u8::MAX)
    }

    /// Where the font's `hdmx` table is described in its directory, and the table: the place of
    /// the entry, the table's first byte and its end.
    pub fn device_table(&self) -> Option<(u32, u32, u32)> {
        let (at, end) = self.span(b"hdmx")?;
        let count = u32::from(u16_at(self.bytes, 4).ok()?);
        let entry = (0..count)
            .map(|n| 12 + n * 16)
            .find(|entry| u32_at(self.bytes, *entry + 8) == Ok(at))?;
        assert!(at < end, "a table");
        assert!(entry < at, "the directory is first");
        Some((entry, at, end))
    }

    /// Whether `hdmx` has the advances of `size` pixels per em.
    pub fn has_device_row(&self, size: u8) -> bool {
        assert!(size > 0, "a size");
        let found = self.device_row(size);
        assert!(found.is_none() || self.device_advances != 0, "a row of the table");
        found.is_some()
    }

    /// Glyph `glyph`'s left side bearing in font units: from its origin to its outline.
    pub(crate) fn side_bearing(&self, glyph: u16) -> i16 {
        let (glyph, long) = (u32::from(glyph), u32::from(self.long_metrics));
        let at = if glyph < long { glyph * 4 + 2 } else { long * 4 + (glyph - long) * 2 };
        assert!(long >= 1, "a metric at least");
        assert!(at >= 2, "after an advance");
        i16_at(self.bytes, self.hmtx + at).unwrap_or(0)
    }

    /// The advances of the font at `pixels` per em, as Windows spaces text: whole pixels, the
    /// `hdmx` table's where it has the size (what hinting makes of them) and the rounded
    /// advance where not. An em that is not whole, which Windows never draws, keeps its exact
    /// advances.
    pub fn advances(&self, pixels: f32) -> Advances<'_> {
        assert!(pixels > 0.0 && pixels.is_finite(), "a size");
        let whole = whole_pixels(pixels);
        let row = whole.and_then(|em| self.device_row(em)).unwrap_or(0);
        assert!(row == 0 || whole.is_some(), "only whole sizes have rows");
        let scale = pixels / f32::from(self.units_per_em);
        Advances { font: self, row, scale, whole: whole.is_some() }
    }

    /// Where `hdmx` keeps the advances of `em` pixels, a byte a glyph.
    fn device_row(&self, em: u8) -> Option<u32> {
        let (bytes, table) = (self.bytes, self.device_advances);
        if table == 0 {
            return None;
        }
        let count = u32::from(u16_at(bytes, table + 2).ok()?).min(256);
        let stride = u32_at(bytes, table + 4).ok()?;
        if stride < u32::from(self.glyphs) + 2 || stride > 1 << 17 {
            return None;
        }
        let at = (0..count)
            .map(|n| table + 8 + n * stride)
            .find(|at| bytes.get(*at as usize) == Some(&em))?;
        assert!(at > table, "rows follow the header");
        assert!(stride > u32::from(self.glyphs), "a byte a glyph");
        ((at + stride) as usize <= bytes.len()).then_some(at + 2)
    }

    /// How wide `text` is at `pixels` per em, as [`draw_text`] spaces it.
    pub fn width(&self, text: impl Iterator<Item = char>, pixels: f32) -> f32 {
        let advances = self.advances(pixels);
        let wide: f32 = text.map(|c| advances.of(self.glyph(c))).sum();
        assert!(wide >= 0.0 && wide.is_finite(), "a width");
        wide
    }

    /// A line at `pixels` per em: the whole pixels above and below its baseline (`tmAscent`
    /// and `tmDescent`), the `VDMX` table's where it has the size, and the rounded ones where
    /// not; exact for an em that is not whole.
    pub fn line(&self, pixels: f32) -> (f32, f32) {
        assert!(pixels > 0.0 && pixels.is_finite(), "a size");
        let scale = pixels / f32::from(self.units_per_em);
        let exact = (f32::from(self.ascender) * scale, -f32::from(self.descender) * scale);
        let Some(em) = whole_pixels(pixels) else { return exact };
        let held = self.device_line(em);
        let line = held.unwrap_or(((exact.0 + 0.5).floor_like(), (exact.1 + 0.5).floor_like()));
        assert!(line.0 >= 0.0 && line.1 >= 0.0, "a line around its baseline");
        line
    }

    /// The `VDMX` table's line for `em` pixels, from the group for square pixels: the first
    /// whose ratio covers 1 to 1, or is all zeros (every ratio). Only a group measured over the
    /// Windows character set (its first byte 1) counts, as Arial's are: Tahoma's only group is
    /// measured over every glyph, and Windows gives Tahoma the rounded line (14 pixels at 12
    /// and 19 at 16, where its table has 16 and 21), which the original's pictures show too
    /// (`notes/interface.md` 4.1).
    fn device_line(&self, em: u8) -> Option<(f32, f32)> {
        let (bytes, table) = (self.bytes, self.device_heights);
        if table == 0 {
            return None;
        }
        let ratios = u32::from(u16_at(bytes, table + 4).ok()?).min(64);
        let square = (0..ratios).find(|n| {
            let at = (table + 6 + n * 4) as usize;
            let Some(&[set, across, first, last]) = bytes.get(at..at + 4) else { return false };
            set == 1 && (across == 0 || (first <= across && across <= last) || first == 0)
        })?;
        let group = table + u32::from(u16_at(bytes, table + 6 + ratios * 4 + square * 2).ok()?);
        let records = u32::from(u16_at(bytes, group).ok()?).min(256);
        let at = (0..records)
            .map(|n| group + 4 + n * 6)
            .find(|at| u16_at(bytes, *at) == Ok(u16::from(em)))?;
        let (top, bottom) = (i16_at(bytes, at + 2).ok()?, i16_at(bytes, at + 4).ok()?);
        assert!(group > table && at > group, "records follow their group's header");
        assert!(square < ratios, "a group of the table");
        (top >= 0 && bottom <= 0).then(|| (f32::from(top), -f32::from(bottom)))
    }

    /// Glyph `glyph`'s bytes in `glyf`, empty for a glyph with no outline.
    pub(crate) fn glyph_bytes(&self, glyph: u16) -> Result<(u32, u32), FontError> {
        if glyph >= self.glyphs {
            return Err(FontError::Truncated);
        }
        let n = u32::from(glyph);
        let (start, end) = if self.long_loca {
            (u32_at(self.bytes, self.loca + n * 4)?, u32_at(self.bytes, self.loca + n * 4 + 4)?)
        } else {
            let half = |at| u16_at(self.bytes, at).map(|v| u32::from(v) * 2);
            (half(self.loca + n * 2)?, half(self.loca + n * 2 + 2)?)
        };
        if end < start || (self.glyf + end) as usize > self.bytes.len() {
            return Err(FontError::Truncated);
        }
        assert!(start <= end);
        assert!(glyph < self.glyphs, "a glyph the font has");
        Ok((self.glyf + start, end - start))
    }
}

/// `pixels` as a whole em a device table can hold, when it is one.
fn whole_pixels(pixels: f32) -> Option<u8> {
    assert!(pixels > 0.0, "a size");
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "in range")]
    let whole = if pixels < 256.0 { pixels as u8 } else { return None };
    assert!(f32::from(whole) <= pixels, "rounded down");
    (whole > 0 && pixels == f32::from(whole)).then_some(whole)
}

/// A font's advances at one size ([`Font::advances`]).
#[derive(Clone, Copy, Debug)]
pub struct Advances<'a> {
    font: &'a Font<'a>,
    /// Where the size's bytes are in `hdmx`, 0 for none.
    row: u32,
    scale: f32,
    whole: bool,
}

impl Advances<'_> {
    /// How far glyph `glyph` moves the pen, in pixels.
    pub fn of(&self, glyph: u16) -> f32 {
        if self.row != 0 && glyph < self.font.glyphs {
            let held = self.font.bytes[(self.row + u32::from(glyph)) as usize];
            return f32::from(held);
        }
        let exact = f32::from(self.font.advance(glyph)) * self.scale;
        assert!(exact >= 0.0, "rightward");
        let advance = if self.whole { (exact + 0.5).floor_like() } else { exact };
        assert!((advance - exact).abs() <= 1.0, "within a pixel");
        advance
    }
}

/// The Unicode BMP subtable (platform 3 encoding 1, or platform 0) of format 4.
fn unicode_subtable(bytes: &[u8], cmap: u32) -> Result<u32, FontError> {
    let count = u16_at(bytes, cmap + 2)?;
    for n in 0..u32::from(count) {
        let record = cmap + 4 + n * 8;
        let (platform, encoding) = (u16_at(bytes, record)?, u16_at(bytes, record + 2)?);
        let at = cmap + u32_at(bytes, record + 4)?;
        let unicode = (platform == 3 && encoding == 1) || platform == 0;
        if unicode && u16_at(bytes, at)? == 4 {
            assert!(at > cmap);
            assert!(record > cmap, "records follow the header");
            return Ok(at);
        }
    }
    Err(FontError::Unsupported)
}

/// A glyph's outline: points in font units with their on-curve flags, and contour ends.
#[derive(Debug)]
pub struct Outline {
    pub points: [(f32, f32, bool); POINTS_MAX],
    pub ends: [u16; CONTOURS_MAX],
    pub point_count: usize,
    pub contour_count: usize,
}

impl Outline {
    pub const fn new() -> Outline {
        Outline {
            points: [(0.0, 0.0, false); POINTS_MAX],
            ends: [0; CONTOURS_MAX],
            point_count: 0,
            contour_count: 0,
        }
    }
}

impl Default for Outline {
    fn default() -> Self {
        let outline = Outline::new();
        assert!(outline.point_count == 0 && outline.contour_count == 0, "empty");
        assert_eq!(outline.points.len(), POINTS_MAX, "room for a glyph's points");
        outline
    }
}

impl Font<'_> {
    /// Glyph `glyph`'s outline into `out` (cleared first): a simple glyph's contours, or a
    /// composite's simple parts placed by their offsets.
    pub fn outline(&self, glyph: u16, out: &mut Outline) -> Result<(), FontError> {
        (out.point_count, out.contour_count) = (0, 0);
        let (at, length) = self.glyph_bytes(glyph)?;
        if length == 0 {
            return Ok(());
        }
        let contours = i16_at(self.bytes, at)?;
        if contours >= 0 {
            return self.simple(at, (0.0, 0.0), out);
        }
        // A composite: each part is a glyph and an offset; parts that are composite themselves
        // are skipped (one level, no recursion).
        let mut cursor = at + 10;
        for _ in 0..64 {
            let flags = u16_at(self.bytes, cursor)?;
            let part = u16_at(self.bytes, cursor + 2)?;
            let words = flags & 1 != 0;
            let (dx, dy) = if words {
                (i16_at(self.bytes, cursor + 4)?, i16_at(self.bytes, cursor + 6)?)
            } else {
                let byte = |o: u32| {
                    self.bytes
                        .get((cursor + o) as usize)
                        .map(|b| i16::from(i8::from_be_bytes([*b])))
                };
                (byte(4).ok_or(FontError::Truncated)?, byte(5).ok_or(FontError::Truncated)?)
            };
            cursor += if words { 8 } else { 6 };
            cursor += match flags {
                f if f & 0x08 != 0 => 2,
                f if f & 0x40 != 0 => 4,
                f if f & 0x80 != 0 => 8,
                _ => 0,
            };
            let (part_at, part_length) = self.glyph_bytes(part)?;
            let offsets = flags & 2 != 0;
            if part_length > 0 && offsets && i16_at(self.bytes, part_at)? >= 0 {
                self.simple(part_at, (f32::from(dx), f32::from(dy)), out)?;
            }
            if flags & 0x20 == 0 {
                break;
            }
        }
        assert!(out.point_count <= POINTS_MAX && out.contour_count <= CONTOURS_MAX);
        assert!(out.point_count == 0 || out.contour_count > 0, "points belong to contours");
        Ok(())
    }

    /// Appends a simple glyph at `at`, moved by `offset`, to `out`.
    pub(crate) fn simple(
        &self,
        at: u32,
        offset: (f32, f32),
        out: &mut Outline,
    ) -> Result<(), FontError> {
        let bytes = self.bytes;
        let contours = usize::try_from(i16_at(bytes, at)?).map_err(|_| FontError::Unsupported)?;
        if out.contour_count + contours > CONTOURS_MAX {
            return Err(FontError::Unsupported);
        }
        let ends_at = at + 10;
        let contours_u32 = u32::try_from(contours).map_err(|_| FontError::Unsupported)?;
        let last = if contours == 0 { 0 } else { u16_at(bytes, ends_at + (contours_u32 - 1) * 2)? };
        let points = if contours == 0 { 0 } else { usize::from(last) + 1 };
        if out.point_count + points > POINTS_MAX {
            return Err(FontError::Unsupported);
        }
        let base = out.point_count;
        for (c, c_u32) in (0..contours).zip(0u32..) {
            let end = u16_at(bytes, ends_at + c_u32 * 2)?;
            out.ends[out.contour_count + c] =
                u16::try_from(base + usize::from(end)).map_err(|_| FontError::Unsupported)?;
        }
        let instructions = u32::from(u16_at(bytes, ends_at + contours_u32 * 2)?);
        let flags_at = ends_at + contours_u32 * 2 + 2 + instructions;
        let mut flags = [0u8; POINTS_MAX];
        let cursor = read_flags(bytes, flags_at, &mut flags[..points])?;
        let cursor = read_coordinates(bytes, cursor, &flags[..points], (0x02, 0x10), |n, v| {
            out.points[base + n].0 = v
        })?;
        read_coordinates(bytes, cursor, &flags[..points], (0x04, 0x20), |n, v| {
            out.points[base + n].1 = v
        })?;
        for (n, flag) in flags[..points].iter().enumerate() {
            let point = &mut out.points[base + n];
            *point = (point.0 + offset.0, point.1 + offset.1, flag & 1 != 0);
        }
        (out.point_count, out.contour_count) = (base + points, out.contour_count + contours);
        assert!(out.point_count <= POINTS_MAX);
        assert!(out.contour_count <= CONTOURS_MAX);
        Ok(())
    }
}

/// Reads `flags.len()` point flags from `at`, expanding repeats; returns the offset after them.
fn read_flags(bytes: &[u8], at: u32, flags: &mut [u8]) -> Result<u32, FontError> {
    let (mut cursor, mut n) = (at, 0usize);
    while n < flags.len() {
        let flag = *bytes.get(cursor as usize).ok_or(FontError::Truncated)?;
        cursor += 1;
        let mut repeat = 0usize;
        if flag & 0x08 != 0 {
            repeat = usize::from(*bytes.get(cursor as usize).ok_or(FontError::Truncated)?);
            cursor += 1;
        }
        for _ in 0..=repeat {
            if n < flags.len() {
                flags[n] = flag;
                n += 1;
            }
        }
    }
    assert_eq!(n, flags.len(), "every point has a flag");
    assert!(cursor >= at);
    Ok(cursor)
}

/// Reads one coordinate per point, each a byte (sign in `same`) or a word or unchanged, and
/// hands each absolute value to `set`; returns the offset after them.
fn read_coordinates(
    bytes: &[u8],
    at: u32,
    flags: &[u8],
    (short, same): (u8, u8),
    mut set: impl FnMut(usize, f32),
) -> Result<u32, FontError> {
    let (mut cursor, mut value) = (at, 0i32);
    for (n, flag) in flags.iter().enumerate() {
        if flag & short != 0 {
            let byte = i32::from(*bytes.get(cursor as usize).ok_or(FontError::Truncated)?);
            cursor += 1;
            value += if flag & same != 0 { byte } else { -byte };
        } else if flag & same == 0 {
            value += i32::from(i16_at(bytes, cursor)?);
            cursor += 2;
        }
        #[allow(clippy::cast_precision_loss, reason = "font units")]
        set(n, value as f32);
    }
    assert!(cursor >= at);
    assert!(value.abs() < 1 << 20 || flags.is_empty(), "coordinates in font units");
    Ok(cursor)
}

/// A coverage buffer: `width × height` values, 0 to 1.
#[derive(Debug)]
pub struct Coverage<'a> {
    pub width: u32,
    pub height: u32,
    pub values: &'a mut [f32],
}

/// Adds line `(x0, y0)–(x1, y1)` (pixels, y down) to the accumulation buffer: in each row it
/// crosses, the signed height it spans, split across the cells it passes through by where it
/// passes (exact area coverage; the row's running sum is the winding).
fn line(cover: &mut Coverage<'_>, (x0, y0): (f32, f32), (x1, y1): (f32, f32)) {
    if y0 == y1 || !(x0.is_finite() && x1.is_finite() && y0.is_finite() && y1.is_finite()) {
        return;
    }
    let (direction, (xa, ya), (xb, yb)) =
        if y0 < y1 { (1.0, (x0, y0), (x1, y1)) } else { (-1.0, (x1, y1), (x0, y0)) };
    #[allow(clippy::cast_precision_loss, reason = "small buffers")]
    let (w, h) = (cover.width as f32, cover.height as f32);
    let slope = (xb - xa) / (yb - ya);
    let (top, bottom) = (ya.max(0.0), yb.min(h));
    if top >= bottom {
        return;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
    let (first, last) = (top as u32, (bottom.ceil_like() as u32).min(cover.height));
    for row in first..last {
        #[allow(clippy::cast_precision_loss, reason = "small buffers")]
        let (r0, r1) = (top.max(row as f32), bottom.min(row as f32 + 1.0));
        if r1 <= r0 {
            continue;
        }
        let (xs, xe) = (xa + (r0 - ya) * slope, xa + (r1 - ya) * slope);
        cells(cover, row, (xs.clamp(0.0, w), xe.clamp(0.0, w)), direction * (r1 - r0));
    }
    assert!(last <= cover.height);
    assert!(first <= last, "rows in order");
}

/// Spreads a row's piece of a line, from x `xs` to `xe` over height `dy`, across its cells.
fn cells(cover: &mut Coverage<'_>, row: u32, (xs, xe): (f32, f32), dy: f32) {
    let width = cover.width;
    let at = |x: u32| (row * (width + 1) + x) as usize;
    let (left, right) = (xs.min(xe), xs.max(xe));
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to the row"
    )]
    let (c0, c1) = ((left as u32).min(width), (right as u32).min(width));
    for c in c0..=c1 {
        #[allow(clippy::cast_precision_loss, reason = "small buffers")]
        let (cell_left, cell_right) = (c as f32, c as f32 + 1.0);
        let (a, b) = (left.max(cell_left), right.min(cell_right));
        // The share of the height in this cell: all of it for a vertical piece.
        let share = if right > left {
            (b - a).max(0.0) / (right - left)
        } else if c == c0 {
            1.0
        } else {
            0.0
        };
        if share == 0.0 {
            continue;
        }
        let middle = ((a + b) * 0.5 - cell_left).clamp(0.0, 1.0);
        let part = dy * share;
        cover.values[at(c)] += part * (1.0 - middle);
        if c < width {
            cover.values[at(c + 1)] += part * middle;
        }
    }
    assert!(c0 <= c1 && c1 <= width);
    assert!(dy.abs() <= 1.0 + 1.0e-5, "a row's piece spans at most a row");
}

/// The smallest whole number at least `self`, without `std`.
trait CeilLike {
    fn ceil_like(self) -> f32;
}

impl CeilLike for f32 {
    fn ceil_like(self) -> f32 {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_precision_loss,
            reason = "small buffers"
        )]
        let whole = self as i32 as f32;
        let ceiling = if whole < self { whole + 1.0 } else { whole };
        assert!(ceiling >= self || !self.is_finite());
        assert!(ceiling - self < 1.0 || !self.is_finite(), "within a step");
        ceiling
    }
}

/// Fills `outline` at `scale` pixels per font unit, its origin (baseline left) at `origin`
/// (pixels, y down), into `cover` by the non-zero rule. `scratch` holds `(width + 1) × height`
/// accumulations. Returns the pixels with any coverage.
pub fn fill(
    outline: &Outline,
    scale: f32,
    origin: (f32, f32),
    cover: &mut Coverage<'_>,
    scratch: &mut [f32],
) -> u32 {
    let (width, height) = (cover.width, cover.height);
    assert!(scratch.len() >= ((width + 1) * height) as usize, "room to accumulate");
    assert_eq!(cover.values.len(), (width * height) as usize, "a value per pixel");
    let accumulate = &mut scratch[..((width + 1) * height) as usize];
    accumulate.fill(0.0);
    let mut acc = Coverage { width, height, values: accumulate };
    let place = |p: (f32, f32)| (origin.0 + p.0 * scale, origin.1 - p.1 * scale);
    let mut start = 0usize;
    for &end in &outline.ends[..outline.contour_count] {
        let end = usize::from(end);
        if end < start || end >= outline.point_count {
            break;
        }
        contour(&outline.points[start..=end], &mut |a, b| line(&mut acc, place(a), place(b)));
        start = end + 1;
    }
    let mut covered = 0u32;
    for row in 0..height {
        let mut winding = 0.0f32;
        for x in 0..width {
            winding += acc.values[(row * (width + 1) + x) as usize];
            let value = winding.abs().min(1.0);
            cover.values[(row * width + x) as usize] = value;
            covered += u32::from(value > 0.0);
        }
    }
    assert!(covered <= width * height);
    covered
}

/// Walks one closed contour of on- and off-curve points as lines, flattening each quadratic
/// curve (an off-curve point between two on-curve ones, implied midpoints between two off-curve
/// points) into `CURVE_STEPS` lines.
fn contour(points: &[(f32, f32, bool)], emit: &mut impl FnMut((f32, f32), (f32, f32))) {
    let count = points.len();
    if count < 2 {
        return;
    }
    let point = |n: usize| points[n % count];
    let mid = |a: (f32, f32, bool), b: (f32, f32, bool)| ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
    // Start on an on-curve point, or the midpoint of the first two off-curve ones.
    let first_on = (0..count).find(|n| points[*n].2);
    let (start_index, start) = match first_on {
        Some(n) => (n, (points[n].0, points[n].1)),
        None => (0, mid(points[0], points[1 % count])),
    };
    assert!(start_index < count, "a start on the contour");
    let mut current = start;
    let mut control: Option<(f32, f32)> = None;
    let mut lines = 0usize;
    for step in 1..=count {
        let p = point(start_index + step);
        let here = (p.0, p.1);
        match (p.2, control) {
            (true, None) => {
                emit(current, here);
                current = here;
                lines += 1;
            }
            (true, Some(c)) => {
                lines += curve(current, c, here, emit);
                current = here;
                control = None;
            }
            (false, None) => control = Some(here),
            (false, Some(c)) => {
                let between = ((c.0 + here.0) * 0.5, (c.1 + here.1) * 0.5);
                lines += curve(current, c, between, emit);
                current = between;
                control = Some(here);
            }
        }
    }
    if let Some(c) = control {
        lines += curve(current, c, start, emit);
    } else if current != start {
        emit(current, start);
        lines += 1;
    }
    assert!(lines <= count * CURVE_STEPS as usize + 2, "a bounded contour");
}

/// A quadratic curve from `a` through control `c` to `b`, as lines; returns how many.
fn curve(
    a: (f32, f32),
    c: (f32, f32),
    b: (f32, f32),
    emit: &mut impl FnMut((f32, f32), (f32, f32)),
) -> usize {
    let mut previous = a;
    for step in 1..=CURVE_STEPS {
        #[allow(clippy::cast_precision_loss, reason = "small counts")]
        let t = step as f32 / CURVE_STEPS as f32;
        let u = 1.0 - t;
        let next = (
            u * u * a.0 + 2.0 * u * t * c.0 + t * t * b.0,
            u * u * a.1 + 2.0 * u * t * c.1 + t * t * b.1,
        );
        emit(previous, next);
        previous = next;
    }
    assert!((previous.0 - b.0).abs() < 1.0e-3 && (previous.1 - b.1).abs() < 1.0e-3, "ends at b");
    CURVE_STEPS as usize
}

use crate::interface::{Glyph, Primitive};

/// Glyph cells `draw_text` fills at most, a side.
pub const CELL_MAX: u32 = 128;
const _: () = assert!(CELL_MAX * CELL_MAX < 1 << 20, "a small cell");

/// The scratch `draw_text` works in: the font last hinted and its glyph, an outline, a cell's
/// coverage and its accumulations. Keep one between texts: a font's programs run once a size.
#[derive(Debug)]
pub struct TextScratch {
    pub hinter: crate::hint::Hinter,
    pub scan: crate::scan::ScanScratch,
    pub outline: Outline,
    pub coverage: [f32; (CELL_MAX * CELL_MAX) as usize],
    pub accumulate: [f32; ((CELL_MAX + 1) * CELL_MAX) as usize],
}

impl TextScratch {
    /// A scratch to keep on the heap: it is about 400 KB.
    #[allow(clippy::large_stack_arrays, reason = "built once and boxed by the caller")]
    pub const fn new() -> TextScratch {
        TextScratch {
            hinter: crate::hint::Hinter::new(),
            scan: crate::scan::ScanScratch::new(),
            outline: Outline::new(),
            coverage: [0.0; (CELL_MAX * CELL_MAX) as usize],
            accumulate: [0.0; ((CELL_MAX + 1) * CELL_MAX) as usize],
        }
    }
}

impl Default for TextScratch {
    fn default() -> Self {
        let scratch = TextScratch::new();
        assert_eq!(scratch.coverage.len(), (CELL_MAX * CELL_MAX) as usize, "a cell's values");
        assert_eq!(scratch.accumulate.len(), ((CELL_MAX + 1) * CELL_MAX) as usize, "and sums");
        scratch
    }
}

/// Draws `text` in `font` at `pixels` per em, its baseline starting at `(x, y)`, in `colour`
/// (`0x00RRGGBB`) blended by coverage into `frame`. Returns the width advanced, in pixels.
pub fn draw_text(
    font: &Font<'_>,
    text: &str,
    (pixels, colour): (f32, u32),
    (x, y): (f32, f32),
    frame: &mut crate::interface::Frame<'_>,
    scratch: &mut TextScratch,
) -> f32 {
    let advanced =
        draw_text_clipped(font, text, (pixels, colour), (x, y, f32::INFINITY), frame, scratch);
    assert!(advanced >= 0.0, "text advances rightward");
    advanced
}

/// As [`draw_text`], with nothing drawn at or right of the pixel column `right`: a glyph
/// crossing it keeps only its columns left of it, and the glyphs after it are not drawn, as a
/// clip rectangle cuts text by pixel (`UIForm::DrawClippedText` clips a label's text to the
/// label). Returns the width advanced up to the last glyph drawn, in pixels.
pub fn draw_text_clipped(
    font: &Font<'_>,
    text: &str,
    (pixels, colour): (f32, u32),
    (x, y, right): (f32, f32, f32),
    frame: &mut crate::interface::Frame<'_>,
    scratch: &mut TextScratch,
) -> f32 {
    assert!(!right.is_nan(), "a clip edge");
    let clip = [f32::NEG_INFINITY, f32::NEG_INFINITY, right, f32::INFINITY];
    let advanced = draw_text_within(font, text, (pixels, colour), (x, y), clip, frame, scratch);
    assert!(advanced >= 0.0, "text advances rightward");
    advanced
}

/// As [`draw_text`], with only the pixels inside `clip` drawn (`[left, top, right, bottom]`,
/// a pixel at `(px, py)` inside when `left <= px < right` and `top <= py < bottom`), as GDI's
/// `ExtTextOut` with `ETO_CLIPPED` cuts text to a rectangle (`DX7Rasterizer::Draw(GEText *,
/// GERectangle const &, ...)`). A glyph wholly outside is skipped, and past the right edge the
/// glyphs after it are not drawn. Returns the width advanced up to the last glyph drawn.
pub fn draw_text_within(
    font: &Font<'_>,
    text: &str,
    (pixels, colour): (f32, u32),
    (x, y): (f32, f32),
    clip: [f32; 4],
    frame: &mut crate::interface::Frame<'_>,
    scratch: &mut TextScratch,
) -> f32 {
    assert!(pixels > 0.0 && pixels.is_finite(), "a size");
    assert!(clip.iter().all(|c| !c.is_nan()), "clip edges");
    let [clip_left, clip_top, right, clip_bottom] = clip;
    let scale = pixels / f32::from(font.units_per_em);
    let ascent = f32::from(font.ascender) * scale;
    let cell_height = ((f32::from(font.ascender) - f32::from(font.descender)) * scale).ceil_like();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a small cell")]
    let height = (cell_height as u32 + 2).min(CELL_MAX);
    let advances = font.advances(pixels);
    let (hinted, dark) = (hinted_look(font, pixels), is_dark(colour));
    let mut pen = x;
    for c in text.chars().take(256) {
        let glyph = font.glyph(c);
        let advance = advances.of(glyph);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a small cell")]
        let width = ((advance.ceil_like() as u32) + 4).min(CELL_MAX);
        // The cell's origin sits two pixels in, on the baseline one pixel below the ascent.
        let left = pen.floor_like() - 2.0;
        // A hinted glyph stands on a whole pixel, as GDI's do.
        let across = if hinted.is_some() { 2.0 } else { pen - left };
        let origin = (across, ascent.ceil_like() + 1.0);
        #[allow(clippy::cast_possible_truncation, reason = "on-screen positions")]
        let at = (left as i64, (y - origin.1) as i64);
        // The columns of the cell left of the clip: all of them, some, or none (then neither
        // this glyph nor any after it shows).
        let kept = if right.is_finite() { (right - left).ceil_like() } else { f32::MAX };
        if kept <= 0.0 {
            break;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "positive")]
        let columns = if kept >= width as f32 { u32::MAX } else { kept as u32 };
        #[allow(clippy::cast_precision_loss, reason = "on-screen positions")]
        let window =
            cell_window((left, at.1 as f32), (width, height), (clip_left, clip_top, clip_bottom));
        pen += advance;
        let Some(window) = window else { continue };
        let size = pixels.to_bits();
        let offset = origin.0.to_bits();
        let key = Glyph { font: font.id(), glyph, size, offset, dark, columns, window };
        let held = frame.quads().is_some_and(|quads| {
            quads.record(Primitive::Glyph { glyph: key, at, colour, cover: None })
        });
        if held {
            continue;
        }
        let drawn = match hinted {
            Some(look) => draw_hinted(font, glyph, (look, dark), origin, (width, height), scratch),
            None => None,
        };
        let drawn = drawn.unwrap_or_else(|| {
            let outlined = font.outline(glyph, &mut scratch.outline).is_ok();
            if outlined && scratch.outline.point_count > 0 {
                let values = &mut scratch.coverage[..(width * height) as usize];
                let mut cover = Coverage { width, height, values };
                fill(&scratch.outline, scale, origin, &mut cover, &mut scratch.accumulate);
                return true;
            }
            false
        });
        if drawn {
            let values = &mut scratch.coverage[..(width * height) as usize];
            let mut cover = Coverage { width, height, values };
            cut(&mut cover, columns, window);
            match frame.quads() {
                Some(quads) => {
                    let cover = Some(&cover);
                    let kept = quads.record(Primitive::Glyph { glyph: key, at, colour, cover });
                    assert!(kept || cover.is_some(), "a glyph given with its coverage");
                }
                None => blend(frame, &cover, at, colour),
            }
        }
    }
    assert!(pen >= x, "text advances rightward");
    pen - x
}

/// How Windows would hint text of `pixels` per em, when it would: text of a whole size, in a
/// font whose `gasp` table asks for it there.
fn hinted_look(font: &Font<'_>, pixels: f32) -> Option<(u32, Look)> {
    assert!(pixels > 0.0, "a size");
    let size = u32::from(whole_pixels(pixels)?);
    let (hinted, grey) = font.smoothing(size);
    assert!(size > 0, "a size in pixels");
    // Unhinted text would be grey by the same fill; the exact one serves.
    hinted.then_some((size, if grey { Look::Grey } else { Look::Plain }))
}

/// Whether text of `colour` is darker than what it is drawn over, as far as the colour tells:
/// a shadow, or black on a light page.
fn is_dark(colour: u32) -> bool {
    let brightest = [16, 8, 0].map(|shift| colour >> shift & 0xff).into_iter().max().unwrap_or(0);
    assert!(brightest <= 255, "a channel");
    brightest < 128
}

/// What part of its colour a pixel takes when GDI draws light text over dark with so many
/// sixteenths of it covered, in 255ths; dark text over light leaves as much of what is under
/// it as light text with the rest covered would cover. Read from what GDI drew, in fifteen
/// colours over others (`notes/interface.md` 4.3).
const SMOOTHING: [f32; 17] = [
    0.0, 77.5, 104.6, 124.4, 140.6, 155.0, 167.4, 178.8, 189.3, 199.1, 208.4, 217.1, 225.5, 233.4,
    240.7, 248.2, 255.0,
];

/// The alpha of a grey pixel for its shade ([`crate::scan::fill`]: fifteenths, none for one
/// sample alone), as GDI has it.
fn smoothed(shade: f32, dark: bool) -> f32 {
    assert!((0.0..=1.0).contains(&shade), "a shade");
    if shade <= 0.0 {
        return 0.0;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 15")]
    let covered = (shade * 15.0 + 0.5) as usize + 1;
    let part = if dark { 255.0 - SMOOTHING[16 - covered] } else { SMOOTHING[covered] };
    assert!(part > 0.0, "something shows");
    part / 255.0
}

/// Draws `glyph` as Windows does, hinted, into the scratch's coverage, its origin whole pixels
/// into a cell: whether it has an outline, or `None` when the font's programs cannot be run.
fn draw_hinted(
    font: &Font<'_>,
    glyph: u16,
    ((size, look), dark): ((u32, Look), bool),
    origin: (f32, f32),
    (width, height): (u32, u32),
    scratch: &mut TextScratch,
) -> Option<bool> {
    assert!(width <= CELL_MAX && height <= CELL_MAX, "a cell");
    let hinter = &mut scratch.hinter;
    hinter.prepare(font, size, look).ok()?;
    hinter.hint(font, glyph, &mut scratch.outline).ok()?;
    if hinter.point_count == 0 {
        return Some(false);
    }
    let state = hinter.state();
    let dropouts = state.fills_dropouts(size).then(|| Dropouts::of(state.scan_type)).flatten();
    #[allow(clippy::cast_possible_truncation, reason = "whole pixels in a cell")]
    let origin = (origin.0 as i32, origin.1 as i32);
    let shape = Shape {
        points: &hinter.points[..hinter.point_count as usize],
        ends: &hinter.ends[..hinter.contour_count as usize],
        origin,
    };
    let values = &mut scratch.coverage[..(width * height) as usize];
    let mut cover = Coverage { width, height, values };
    let samples = if look == Look::Grey { 4 } else { 1 };
    if !crate::scan::fill(&shape, samples, dropouts, &mut cover, &mut scratch.scan) {
        return None;
    }
    if look == Look::Grey {
        values_smoothed(cover.values, dark);
    }
    // GDI draws nothing above the line the text stands on.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "small")]
    let above = origin.1 - font.line(size as f32).0 as i32;
    let above = u32::try_from(above).unwrap_or(0).min(height);
    cover.values[..(above * width) as usize].fill(0.0);
    assert!(origin.0 >= 0 && origin.1 >= 0, "an origin in the cell");
    Some(true)
}

/// Draws `glyph` at `size` pixels per em as Windows does for ClearType, its origin whole pixels
/// into a cell of `width` by `height`: each row of the scratch's coverage, six values a pixel,
/// then begins with three levels a pixel, red's, green's and blue's, each a sixth of 0 to 6.
/// `None` when the font is not hinted there, or its programs or the cell are too much; false
/// when there is nothing to draw.
pub fn draw_thirds(
    font: &Font<'_>,
    (glyph, size): (u16, u32),
    origin: (i32, i32),
    (width, height): (u32, u32),
    scratch: &mut TextScratch,
) -> Option<bool> {
    assert!(width > 0 && height > 0, "a cell");
    let (hinted, smooth) = font.clear_smoothing(size);
    let samples = width.checked_mul(6)?;
    let count = samples.checked_mul(height)? as usize;
    if !hinted || count > scratch.coverage.len() {
        return None;
    }
    let hinter = &mut scratch.hinter;
    hinter.prepare(font, size, Look::ClearType { smooth }).ok()?;
    hinter.hint(font, glyph, &mut scratch.outline).ok()?;
    if hinter.point_count == 0 {
        return Some(false);
    }
    let state = hinter.state();
    let dropouts = state.fills_dropouts(size).then(|| Dropouts::of(state.scan_type)).flatten();
    let shape = Shape {
        points: &hinter.points[..hinter.point_count as usize],
        ends: &hinter.ends[..hinter.contour_count as usize],
        origin,
    };
    let values = &mut scratch.coverage[..count];
    let mut cover = Coverage { width: samples, height, values };
    let filled = crate::scan::fill_thirds(&shape, smooth, dropouts, &mut cover, &mut scratch.scan);
    assert!(cover.values.iter().take(6).all(|v| (0.0..=1.0).contains(v)), "levels");
    filled.then_some(true)
}

fn values_smoothed(values: &mut [f32], dark: bool) {
    assert!(values.len() <= (CELL_MAX * CELL_MAX) as usize, "a cell");
    const { assert!(SMOOTHING[16] >= 255.0, "covered whole, it is the colour") };
    for value in values.iter_mut().filter(|value| **value > 0.0) {
        *value = smoothed(*value, dark);
    }
}

/// The part of a glyph's cell, its top left at `(left, top)` and `width × height`, that the
/// clip's left, top and bottom keep: the first column, the first row and the end row
/// ([`Glyph::window`], whole parts as [`crate::interface::WHOLE_WINDOW`] has them), or `None`
/// when nothing of it is inside.
fn cell_window(
    (left, top): (f32, f32),
    (width, height): (u32, u32),
    (clip_left, clip_top, clip_bottom): (f32, f32, f32),
) -> Option<[u32; 3]> {
    assert!(width <= CELL_MAX && height <= CELL_MAX, "a cell");
    #[allow(clippy::cast_precision_loss, reason = "small cells")]
    let (wide, high) = (width as f32, height as f32);
    let first_column = if clip_left > left { (clip_left - left).ceil_like() } else { 0.0 };
    let first_row = if clip_top > top { (clip_top - top).ceil_like() } else { 0.0 };
    let end_row = if clip_bottom < top + high { (clip_bottom - top).ceil_like() } else { high };
    if first_column >= wide || first_row >= end_row {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "in the cell")]
    let window = [
        first_column as u32,
        first_row as u32,
        if end_row >= high { u32::MAX } else { end_row as u32 },
    ];
    assert!(window[0] < width && window[1] < height, "something of the cell kept");
    assert!(window[1] < window[2], "rows kept");
    Some(window)
}

/// Clears the coverage outside the columns before `columns` and the window's columns and rows.
fn cut(cover: &mut Coverage<'_>, columns: u32, [first_column, first_row, end_row]: [u32; 3]) {
    let (width, height) = (cover.width, cover.height);
    assert_eq!(cover.values.len() as u64, u64::from(width) * u64::from(height), "a whole cell");
    assert!(first_row < end_row, "rows kept");
    for (row, values) in (0u32..).zip(cover.values.chunks_exact_mut(width as usize)) {
        if row < first_row || row >= end_row {
            values.fill(0.0);
            continue;
        }
        values[..first_column.min(width) as usize].fill(0.0);
        if columns < width {
            values[columns as usize..].fill(0.0);
        }
    }
}

/// Blends a coverage cell into the frame at `(left, top)` in `colour`.
fn blend(
    frame: &mut crate::interface::Frame<'_>,
    cover: &Coverage<'_>,
    (left, top): (i64, i64),
    colour: u32,
) {
    for row in 0..cover.height {
        for column in 0..cover.width {
            let value = cover.values[(row * cover.width + column) as usize];
            let (fx, fy) = (left + i64::from(column), top + i64::from(row));
            let inside =
                fx >= 0 && fy >= 0 && fx < i64::from(frame.width) && fy < i64::from(frame.height);
            if value <= 0.0 || !inside {
                continue;
            }
            #[allow(
                clippy::cast_sign_loss,
                clippy::cast_possible_truncation,
                reason = "inside the frame"
            )]
            let at = (fy as u64 * u64::from(frame.width) + fx as u64) as usize;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 255")]
            let alpha = (value * 255.0 + 0.5) as u32;
            frame.pixels[at] = crate::interface::blend_over(frame.pixels[at], colour, alpha);
        }
    }
    assert!(cover.width <= CELL_MAX && cover.height <= CELL_MAX);
    assert_eq!(colour >> 24, 0, "frames carry no alpha");
}

trait FloorLike {
    fn floor_like(self) -> f32;
}

impl FloorLike for f32 {
    fn floor_like(self) -> f32 {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_precision_loss,
            reason = "screen positions"
        )]
        let whole = self as i32 as f32;
        let floor = if whole > self { whole - 1.0 } else { whole };
        assert!(floor <= self || !self.is_finite());
        assert!(self - floor < 1.0 || !self.is_finite(), "within a step");
        floor
    }
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;
    use super::{
        Coverage, Font, FontError, Outline, TextScratch, draw_text, draw_text_clipped, fill,
        read_coordinates, read_flags, table,
    };
    use crate::interface::Frame;
    use std::boxed::Box;
    use std::vec::Vec;

    fn word(out: &mut Vec<u8>, value: u16) {
        out.extend_from_slice(&value.to_be_bytes());
    }

    /// A glyph's bytes padded to an even length, as a short `loca` requires.
    fn padded(mut bytes: Vec<u8>) -> Vec<u8> {
        if bytes.len() % 2 == 1 {
            bytes.push(0);
        }
        bytes
    }

    /// A small TrueType font built by hand, to the layout `Font::parse` reads: 1000 units per
    /// em, ascender 800, descender -200, four glyphs (empty, a 100 unit square with byte
    /// coordinates, a triangle with one off-curve point and word coordinates after two bytes
    /// of instructions, and a composite of the square twice, once offset by words and once by
    /// bytes), and a format 4 cmap with 'A', 'B' by delta and 'D', 'E' through the glyph array.
    pub(crate) fn build_font(long_loca: bool) -> Vec<u8> {
        let mut head = std::vec![0u8; 54];
        head[18..20].copy_from_slice(&1000u16.to_be_bytes());
        head[50..52].copy_from_slice(&u16::from(long_loca).to_be_bytes());
        let mut maxp = std::vec![0u8; 6];
        maxp[4..6].copy_from_slice(&4u16.to_be_bytes());
        let mut hhea = std::vec![0u8; 36];
        hhea[4..6].copy_from_slice(&800i16.to_be_bytes());
        hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes());
        hhea[34..36].copy_from_slice(&2u16.to_be_bytes());
        let mut hmtx = Vec::new();
        for (advance, side) in [(500u16, 0u16), (600, 0), (0, 0), (0, 0)] {
            word(&mut hmtx, advance);
            word(&mut hmtx, side);
        }
        hmtx.truncate(8 + 4);

        let mut cmap = Vec::new();
        for value in [0u16, 1, 3, 1] {
            word(&mut cmap, value);
        }
        cmap.extend_from_slice(&12u32.to_be_bytes());
        for value in [4u16, 0, 0, 6, 0, 0, 0] {
            word(&mut cmap, value);
        }
        let columns: [[u16; 3]; 4] =
            [[66, 69, 0xffff], [65, 68, 0xffff], [1u16.wrapping_sub(65), 0, 1], [0, 4, 0]];
        for (n, column) in columns.iter().enumerate() {
            if n == 1 {
                word(&mut cmap, 0);
            }
            column.iter().for_each(|v| word(&mut cmap, *v));
        }
        word(&mut cmap, 3);
        word(&mut cmap, 0);

        let mut square = Vec::new();
        for value in [1u16, 0, 0, 100, 100, 3, 0] {
            word(&mut square, value);
        }
        square.extend_from_slice(&[0x31, 0x33, 0x35, 0x23, 100, 100, 100]);
        let mut triangle = Vec::new();
        for value in [1u16, 0, 0, 300, 300, 2, 2, 0x1234] {
            word(&mut triangle, value);
        }
        triangle.extend_from_slice(&[0x31, 0x21, 0x00]);
        for value in [300u16, 0xff6a, 300] {
            word(&mut triangle, value);
        }
        let mut composite = Vec::new();
        for value in [0xffffu16, 0, 0, 0, 0, 0x0023, 1, 500, 0, 0x0002, 1] {
            word(&mut composite, value);
        }
        composite.extend_from_slice(&[0, 100]);
        let glyphs = [Vec::new(), padded(square), padded(triangle), padded(composite)];
        let (mut glyf, mut loca) = (Vec::new(), Vec::new());
        let end = Vec::new();
        for glyph in glyphs.iter().chain([&end]) {
            let offset = u32::try_from(glyf.len()).unwrap();
            if long_loca {
                loca.extend_from_slice(&offset.to_be_bytes());
            } else {
                word(&mut loca, u16::try_from(offset / 2).unwrap());
            }
            glyf.extend_from_slice(glyph);
        }

        let tables: [(&[u8; 4], Vec<u8>); 7] = [
            (b"head", head),
            (b"maxp", maxp),
            (b"hhea", hhea),
            (b"cmap", cmap),
            (b"loca", loca),
            (b"glyf", glyf),
            (b"hmtx", hmtx),
        ];
        let mut font = Vec::new();
        for value in [1u16, 0, 7, 0, 0, 0] {
            word(&mut font, value);
        }
        let mut offset = 12 + 16 * u32::try_from(tables.len()).unwrap();
        for (tag, bytes) in &tables {
            font.extend_from_slice(*tag);
            font.extend_from_slice(&0u32.to_be_bytes());
            font.extend_from_slice(&offset.to_be_bytes());
            font.extend_from_slice(&u32::try_from(bytes.len()).unwrap().to_be_bytes());
            offset += u32::try_from(bytes.len()).unwrap();
        }
        tables.iter().for_each(|(_, bytes)| font.extend_from_slice(bytes));
        font
    }

    /// The parsed font's header fields are read from `head`, `hhea` and `maxp`, and its
    /// `cmap` format 4 maps codes by delta and by the glyph array: a code between segments,
    /// past the last, or outside the BMP is the missing glyph 0.
    #[test]
    fn the_header_and_the_character_map_are_read() {
        let bytes = build_font(false);
        let font = Font::parse(&bytes).unwrap();
        assert_eq!((font.units_per_em, font.ascender, font.descender), (1000, 800, -200));
        assert_eq!((font.glyph('A'), font.glyph('B')), (1, 2), "by delta");
        assert_eq!(font.glyph('D'), 3, "through the glyph array");
        assert_eq!(font.glyph('E'), 0, "an array entry of 0 is the missing glyph");
        assert_eq!(font.glyph('C'), 0, "between segments");
        assert_eq!(font.glyph('Z'), 0, "past the segments");
        assert_eq!(font.glyph('\u{ffff}'), 0, "the last segment's delta wraps to 0");
        assert_eq!(font.glyph('\u{1f600}'), 0, "only the BMP maps");
        assert_eq!(font.id(), bytes.as_ptr() as usize as u64, "identified by where it lives");
    }

    /// Advances come from `hmtx`; a glyph past the long metrics takes the last one's.
    #[test]
    fn advances_repeat_the_last_long_metric() {
        let bytes = build_font(false);
        let font = Font::parse(&bytes).unwrap();
        assert_eq!(font.advance(0), 500);
        assert_eq!(font.advance(1), 600);
        assert_eq!(font.advance(2), 600, "past the two long metrics");
        assert_eq!(font.advance(3), 600);
    }

    /// `build_font`'s font with tables added: the same bytes, the new tables after them.
    fn with_tables(tables: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
        let plain = build_font(false);
        let held = usize::from(u16::from_be_bytes([plain[4], plain[5]]));
        let moved = u32::try_from(16 * tables.len()).unwrap();
        let mut font = plain[..4].to_vec();
        word(&mut font, u16::try_from(held + tables.len()).unwrap());
        font.extend_from_slice(&plain[6..12]);
        for record in plain[12..12 + 16 * held].chunks_exact(16) {
            let offset = u32::from_be_bytes([record[8], record[9], record[10], record[11]]);
            font.extend_from_slice(&record[..8]);
            font.extend_from_slice(&(offset + moved).to_be_bytes());
            font.extend_from_slice(&record[12..]);
        }
        let mut offset = u32::try_from(plain.len()).unwrap() + moved;
        for (tag, bytes) in tables {
            font.extend_from_slice(*tag);
            font.extend_from_slice(&0u32.to_be_bytes());
            font.extend_from_slice(&offset.to_be_bytes());
            font.extend_from_slice(&u32::try_from(bytes.len()).unwrap().to_be_bytes());
            offset += u32::try_from(bytes.len()).unwrap();
        }
        font.extend_from_slice(&plain[12 + 16 * held..]);
        tables.iter().for_each(|(_, bytes)| font.extend_from_slice(bytes));
        font
    }

    /// Windows spaces text by whole pixels. A size in `hdmx` takes its advances and a size in
    /// `VDMX` its line; any other whole size rounds the scaled ones, and an em that is not
    /// whole keeps them exact. A text's width is the sum of what drawing it advances.
    #[test]
    fn device_tables_space_the_text_at_the_sizes_they_hold() {
        let mut advances = std::vec![0u8, 0, 0, 1, 0, 0, 0, 8];
        advances.extend_from_slice(&[12, 9, 6, 9, 7, 8, 0, 0]);
        let mut heights = Vec::new();
        for value in [0u16, 1, 1, 0x0101, 0x0101, 12, 1, 0x0c0c, 12, 11, 0xfffd] {
            word(&mut heights, value);
        }
        let bytes = with_tables(&[(b"hdmx", advances), (b"VDMX", heights)]);
        let font = Font::parse(&bytes).unwrap();
        assert_eq!(font.width("AB".chars(), 12.0), 16.0, "9 and 7 from the table");
        assert_eq!(font.line(12.0), (11.0, 3.0), "from the table");
        assert_eq!(font.width("AB".chars(), 14.0), 16.0, "8.4 twice, rounded");
        assert_eq!(font.line(14.0), (11.0, 3.0), "11.2 and 2.8, rounded");
        assert!((font.width("AB".chars(), 12.5) - 15.0).abs() < 1.0e-4, "exact");
        let mut pixels = std::vec![0u32; 64 * 32];
        let mut frame = Frame::new(64, 32, &mut pixels);
        let mut scratch = Box::new(TextScratch::new());
        let drawn = draw_text(&font, "AB", (12.0, 1), (4.0, 20.0), &mut frame, &mut scratch);
        assert_eq!(drawn, 16.0, "drawn as measured");
        let plain = build_font(false);
        let plain = Font::parse(&plain).unwrap();
        assert_eq!(plain.width("AB".chars(), 12.0), 14.0, "7.2 twice without the table");
        assert_eq!(plain.line(12.0), (10.0, 2.0), "9.6 and 2.4 without the table");
    }

    /// A damaged font is refused, not read past: cut short, a table's tag changed, a zero
    /// em, or a cmap that is not format 4.
    #[test]
    fn a_damaged_font_is_refused() {
        let good = build_font(true);
        assert_eq!(Font::parse(&good[..10]).unwrap_err(), FontError::Truncated);
        let mut missing = good.clone();
        let at = missing.windows(4).position(|w| w == b"hmtx").unwrap();
        missing[at + 3] = b'z';
        assert_eq!(Font::parse(&missing).unwrap_err(), FontError::MissingTable);
        let mut zero_em = good.clone();
        let head = table(&zero_em, b"head").unwrap() as usize;
        zero_em[head + 18..head + 20].fill(0);
        assert_eq!(Font::parse(&zero_em).unwrap_err(), FontError::Unsupported);
        let mut other = good.clone();
        let cmap = table(&other, b"cmap").unwrap() as usize;
        other[cmap + 12..cmap + 14].copy_from_slice(&6u16.to_be_bytes());
        assert_eq!(Font::parse(&other).unwrap_err(), FontError::Unsupported);
        assert!(Font::parse(&good).is_ok(), "the unbroken one reads");
    }

    /// The square's outline is the same through a short and a long `loca`: four on-curve
    /// points from byte coordinates (same-as-previous, positive and negative), one contour.
    #[test]
    fn a_simple_glyph_reads_through_either_loca() {
        for long in [false, true] {
            let bytes = build_font(long);
            let font = Font::parse(&bytes).unwrap();
            let mut outline = Outline::new();
            font.outline(1, &mut outline).unwrap();
            let square = [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)];
            assert_eq!((outline.point_count, outline.contour_count), (4, 1));
            assert_eq!(outline.ends[0], 3);
            for (n, (x, y)) in square.iter().enumerate() {
                assert_eq!(outline.points[n], (*x, *y, true), "point {n}, long loca {long}");
            }
        }
    }

    /// A glyph with word coordinates and instructions to skip reads its off-curve point; the
    /// empty glyph has no points and a glyph the font lacks is an error.
    #[test]
    fn word_coordinates_and_empty_and_missing_glyphs() {
        let bytes = build_font(false);
        let font = Font::parse(&bytes).unwrap();
        let mut outline = Outline::new();
        font.outline(2, &mut outline).unwrap();
        assert_eq!(outline.point_count, 3);
        assert_eq!(outline.points[1], (300.0, 0.0, true));
        assert_eq!(outline.points[2], (150.0, 300.0, false), "relative words, off the curve");
        font.outline(0, &mut outline).unwrap();
        assert_eq!((outline.point_count, outline.contour_count), (0, 0), "cleared, empty");
        assert_eq!(font.outline(4, &mut outline).unwrap_err(), FontError::Truncated);
    }

    /// A composite places its simple parts by their offsets, words for the first and bytes
    /// for the second, and the contour ends follow the points already placed.
    #[test]
    fn a_composite_places_its_parts() {
        let bytes = build_font(true);
        let font = Font::parse(&bytes).unwrap();
        let mut outline = Outline::new();
        font.outline(3, &mut outline).unwrap();
        assert_eq!((outline.point_count, outline.contour_count), (8, 2));
        assert_eq!(outline.ends[..2], [3, 7]);
        assert_eq!(outline.points[0], (500.0, 0.0, true), "the first part, 500 right");
        assert_eq!(outline.points[2], (600.0, 100.0, true));
        assert_eq!(outline.points[4], (0.0, 100.0, true), "the second part, 100 up");
        assert_eq!(outline.points[6], (100.0, 200.0, true));
    }

    /// A repeated flag expands to its count plus one, and a flag run or coordinates cut off by
    /// the end of the bytes are errors.
    #[test]
    fn flags_repeat_and_truncation_errors() {
        let mut flags = [0u8; 4];
        let end = read_flags(&[0x09, 2, 0x01], 0, &mut flags[..4]).unwrap();
        assert_eq!((end, flags), (3, [0x09, 0x09, 0x09, 0x01]));
        assert_eq!(read_flags(&[0x09], 0, &mut flags).unwrap_err(), FontError::Truncated);
        let mut seen = Vec::new();
        let flags = [0x12, 0x02, 0x00];
        let end = read_coordinates(&[5, 7, 0x01, 0x00], 0, &flags, (0x02, 0x10), |n, v| {
            seen.push((n, v));
        });
        assert_eq!(end, Ok(4));
        assert_eq!(seen, [(0, 5.0), (1, -2.0), (2, -2.0 + 256.0)], "byte, negative byte, word");
        let cut = read_coordinates(&[5], 0, &flags, (0x02, 0x10), |_, _| {});
        assert_eq!(cut, Err(FontError::Truncated));
    }

    /// The triangle with one off-curve point is a chord with a parabola over it, 300 wide and
    /// 150 high at the peak: area 2/3 * 300 * 150 = 30000 units, 300 pixels at 0.1. The curve
    /// is flattened into eight lines, whose inscribed polygon has 1 - 1/64 of that area.
    #[test]
    fn a_curve_is_flattened_into_eight_lines() {
        let bytes = build_font(false);
        let font = Font::parse(&bytes).unwrap();
        let mut outline = Outline::new();
        font.outline(2, &mut outline).unwrap();
        let (mut values, mut scratch) = ([0.0f32; 32 * 16], [0.0f32; 33 * 16]);
        let mut cover = Coverage { width: 32, height: 16, values: &mut values };
        fill(&outline, 0.1, (0.0, 16.0), &mut cover, &mut scratch);
        let total: f32 = values.iter().sum();
        assert!((total - 300.0 * 63.0 / 64.0).abs() < 0.05, "area {total}");
    }

    /// Drawing the square at 100 pixels an em fills a 10 pixel square on the baseline and
    /// returns the advance, 60 pixels a glyph (600 units); clipped at a column, the columns beyond it and
    /// the glyphs after are left alone.
    #[test]
    fn text_is_drawn_and_clipped_by_pixel() {
        let bytes = build_font(false);
        let font = Font::parse(&bytes).unwrap();
        let mut scratch = Box::new(TextScratch::new());
        let (red, width) = (0x00ff_0000, 40u32);
        let mut pixels = std::vec![0u32; (width * 100) as usize];
        let mut frame = Frame::new(width, 100, &mut pixels);
        let advanced = draw_text(&font, "A", (100.0, red), (5.0, 90.0), &mut frame, &mut scratch);
        assert_eq!(advanced, 60.0);
        let at = |x: u32, y: u32| (y * width + x) as usize;
        assert_eq!(pixels[at(7, 85)], red, "inside the square");
        assert_eq!(pixels[at(4, 85)], 0, "left of it");
        assert_eq!(pixels[at(7, 90)], 0, "below the baseline");
        assert_eq!(pixels[at(14, 80)], red, "its top right corner");
        assert_eq!(pixels[at(15, 80)], 0, "past it");
        let mut pixels = std::vec![0u32; (width * 100) as usize];
        let mut frame = Frame::new(width, 100, &mut pixels);
        let clipped = (5.0, 90.0, 10.0);
        let advanced =
            draw_text_clipped(&font, "AA", (100.0, red), clipped, &mut frame, &mut scratch);
        assert_eq!(advanced, 60.0, "the second glyph starts past the clip and stops the text");
        assert_eq!(pixels[at(9, 85)], red, "left of the clip");
        assert_eq!(pixels[at(10, 85)], 0, "at it");
        assert_eq!(pixels.iter().filter(|p| **p == red).count(), 5 * 10, "five columns kept");
    }

    /// Text is smoothed as GDI showed it: half covered (8 of 16), light text takes 189 of 255
    /// and dark text leaves as much of what is under it; a whole pixel is the colour's.
    #[test]
    fn smoothing_is_windows() {
        let half = 7.0 / 15.0;
        let parts = [super::smoothed(half, false), super::smoothed(half, true)];
        assert!((parts[0] * 255.0 - 189.3).abs() < 0.01, "{parts:?}");
        assert!((parts[1] * 255.0 - 65.7).abs() < 0.01, "{parts:?}");
        assert_eq!([super::smoothed(1.0, false), super::smoothed(1.0, true)], [1.0; 2]);
        assert_eq!(super::smoothed(0.0, true), 0.0);
        assert!(super::is_dark(0) && super::is_dark(0x40_4040));
        assert!(!super::is_dark(0xff_0000), "red is light");
    }

    /// A 4 × 4 square from (2, 2) to (6, 6) in a 8 × 8 buffer at scale 1, baseline at y 8:
    /// covered fully inside, not at all outside, and drawn clockwise or not, the same.
    #[test]
    fn a_square_fills_exactly() {
        for clockwise in [false, true] {
            let mut outline = Outline::new();
            let corners = [(2.0, 2.0), (6.0, 2.0), (6.0, 6.0), (2.0, 6.0)];
            for (n, (x, y)) in corners.iter().enumerate() {
                let at = if clockwise { 3 - n } else { n };
                outline.points[at] = (*x, *y, true);
            }
            (outline.point_count, outline.contour_count, outline.ends[0]) = (4, 1, 3);
            let mut values = [0.0f32; 64];
            let mut scratch = [0.0f32; 72];
            let mut cover = Coverage { width: 8, height: 8, values: &mut values };
            let covered = fill(&outline, 1.0, (0.0, 8.0), &mut cover, &mut scratch);
            assert_eq!(covered, 16, "sixteen pixels");
            // Font y 2..6 is pixel rows 2..6 (8 − 6 to 8 − 2).
            assert!((values[3 * 8 + 3] - 1.0).abs() < 1.0e-5, "inside is full");
            assert_eq!(values[0], 0.0, "outside is empty");
            let total: f32 = values.iter().sum();
            assert!((total - 16.0).abs() < 1.0e-3, "area 16: {total}");
        }
    }

    /// A half-pixel offset square covers its edge pixels by half.
    #[test]
    fn edges_are_partly_covered() {
        let mut outline = Outline::new();
        for (n, (x, y)) in [(1.5, 1.0), (3.5, 1.0), (3.5, 3.0), (1.5, 3.0)].iter().enumerate() {
            outline.points[n] = (*x, *y, true);
        }
        (outline.point_count, outline.contour_count, outline.ends[0]) = (4, 1, 3);
        let (mut values, mut scratch) = ([0.0f32; 16], [0.0f32; 20]);
        let mut cover = Coverage { width: 4, height: 4, values: &mut values };
        fill(&outline, 1.0, (0.0, 4.0), &mut cover, &mut scratch);
        let row = 4;
        assert!(
            (values[row + 1] - 0.5).abs() < 1.0e-4,
            "left edge half: {:?}",
            &values[row..row + 4]
        );
        assert!((values[row + 2] - 1.0).abs() < 1.0e-4, "middle full");
        assert!((values[row + 3] - 0.5).abs() < 1.0e-4, "right edge half");
    }
}
