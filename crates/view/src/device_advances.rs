//! The advances Windows gives a font at a size its `hdmx` table leaves out: those the glyphs'
//! own programs leave, run in black and white whatever way the text is drawn, or the rounded
//! ones from the size its `LTSH` table says a glyph scales evenly (`notes/interface.md` 4.3).
//! They are written as rows for that table, which [`crate::font::Font::advances`] reads.

use crate::font::{Font, Outline};
use crate::hint::{Hinter, Look};

/// The bytes a row starts with: its size and its widest advance.
pub const ROW_HEADER: u32 = 2;

/// The characters of the Windows code page past ASCII that are not their own code points'.
const HIGH: [u16; 27] = [
    0x20ac, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021, 0x02c6, 0x2030, 0x0160, 0x2039, 0x0152,
    0x017d, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014, 0x02dc, 0x2122, 0x0161, 0x203a,
    0x0153, 0x017e, 0x0178,
];

/// Writes `font`'s row for `size` pixels per em: the size, the widest, and a byte a glyph. The
/// glyphs of the Windows code page take their programs' advances and the others the rounded
/// ones. False when the font's programs cannot be run at the size; the row is then no use.
pub fn write_row(
    font: &Font<'_>,
    size: u8,
    row: &mut [u8],
    (hinter, outline): (&mut Hinter, &mut Outline),
) -> bool {
    assert!(size > 0, "a size");
    assert!(row.len() > usize::from(font.glyph_count()) + 1, "a byte a glyph");
    if hinter.prepare(font, u32::from(size), Look::Plain).is_err() {
        return false;
    }
    let (header, widths) = row.split_at_mut(ROW_HEADER as usize);
    let em = u32::from(font.units_per_em);
    for (glyph, width) in (0..font.glyph_count()).zip(widths.iter_mut()) {
        let twice = 2 * u32::from(font.advance(glyph)) * u32::from(size) + em;
        *width = u8::try_from(twice / (2 * em)).unwrap_or(u8::MAX);
    }
    let own = (32u16..=255).filter(|code| !(0x7f..0xa0).contains(code));
    for code in own.chain(HIGH) {
        let glyph = font.glyph(char::from_u32(u32::from(code)).unwrap_or(' '));
        if size >= font.even_from(glyph) || hinter.hint(font, glyph, outline).is_err() {
            continue;
        }
        let advance = (hinter.advance.max(0) + 32) >> 6;
        widths[usize::from(glyph)] = u8::try_from(advance).unwrap_or(u8::MAX);
    }
    header[0] = size;
    header[1] = widths.iter().copied().max().unwrap_or(0);
    assert!(row[0] == size, "a row of its size");
    true
}
