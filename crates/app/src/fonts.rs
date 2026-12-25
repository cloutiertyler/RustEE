//! The font files as the port reads them: each with the advances Windows works out for the sizes
//! its own table leaves out added to it (`view::device_advances`), so text is as wide as the
//! original's. Read and worked out once a run.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use view::device_advances::{ROW_HEADER, write_row};
use view::font::{Font, Outline};
use view::hint::Hinter;

/// The sizes worked out: the smallest text the game shows to the titles of a 4K screen. Past
/// them, and in a font without the table, an advance is the rounded one.
const SIZES: std::ops::RangeInclusive<u8> = 7..=110;
/// A font file larger than this is not read.
const FILE_BYTES_MAX: usize = 1 << 26;

/// The font file at `path`, its table made whole; none when it is not a font the port reads, or
/// for the empty path of a face the machine does not have.
pub fn read(path: &str) -> Option<Vec<u8>> {
    static READ: Mutex<BTreeMap<String, Arc<[u8]>>> = Mutex::new(BTreeMap::new());
    if path.is_empty() {
        return None;
    }
    let kept = READ.lock().unwrap_or_else(PoisonError::into_inner).get(path).cloned();
    if let Some(kept) = kept {
        assert!(!kept.is_empty(), "only fonts are kept");
        return Some(kept.to_vec());
    }
    let bytes = std::fs::read(path).ok().filter(|b| b.len() <= FILE_BYTES_MAX)?;
    Font::parse(&bytes).ok()?;
    let whole = with_every_size(bytes);
    assert!(!whole.is_empty(), "a font has tables");
    let kept = Arc::from(whole.as_slice());
    READ.lock().unwrap_or_else(PoisonError::into_inner).insert(path.to_owned(), kept);
    Some(whole)
}

/// `bytes` with the rows its `hdmx` table leaves out, in a new table after the file's own.
fn with_every_size(bytes: Vec<u8>) -> Vec<u8> {
    let Ok(font) = Font::parse(&bytes) else { return bytes };
    let Some((entry, at, end)) = font.device_table() else { return bytes };
    let table = &bytes[at as usize..end as usize];
    let word = |n: usize| u32::from_be_bytes(std::array::from_fn(|i| table[n + i]));
    if table.len() < 8 {
        return bytes;
    }
    let (held, stride) = ((word(0) & 0xffff) as usize, word(4) as usize);
    let wanted = usize::from(font.glyph_count()) + ROW_HEADER as usize;
    if stride < wanted || table.len() < 8 + held * stride {
        return bytes;
    }
    let sizes: Vec<u8> = SIZES.filter(|size| !font.has_device_row(*size)).collect();
    let made = rows(&font, &sizes, stride);
    let count = held + made.len() / stride;
    assert!((held..=held + sizes.len()).contains(&count), "a row a size at most");
    let Ok(short) = u16::try_from(count) else { return bytes };
    let mut whole = bytes.clone();
    whole.resize(whole.len().next_multiple_of(4), 0);
    let start = whole.len();
    whole.extend_from_slice(&table[..2]);
    whole.extend_from_slice(&short.to_be_bytes());
    whole.extend_from_slice(&table[4..8 + held * stride]);
    whole.extend_from_slice(&made);
    let length = whole.len() - start;
    let (Ok(start), Ok(length)) = (u32::try_from(start), u32::try_from(length)) else {
        return bytes;
    };
    let entry = entry as usize;
    whole[entry + 8..entry + 12].copy_from_slice(&start.to_be_bytes());
    whole[entry + 12..entry + 16].copy_from_slice(&length.to_be_bytes());
    assert!(whole.len() > bytes.len(), "the file and a table");
    assert!(Font::parse(&whole).is_ok(), "still a font");
    whole
}

/// The rows of `sizes`, `stride` bytes each, worked out side by side: a size takes a millisecond
/// or so. A size the font's programs cannot be run at has no row.
fn rows(font: &Font<'_>, sizes: &[u8], stride: usize) -> Vec<u8> {
    assert!(stride > usize::from(font.glyph_count()), "a byte a glyph");
    assert!(sizes.windows(2).all(|w| w[0] < w[1]), "each size once");
    let threads = std::thread::available_parallelism().map_or(1, usize::from).clamp(1, 8);
    let share = sizes.len().div_ceil(threads).max(1);
    let made: Vec<u8> = std::thread::scope(|scope| {
        let work = |sizes: &[u8]| {
            let mut scratch = (Box::new(Hinter::new()), Box::new(Outline::new()));
            let mut rows = vec![0u8; sizes.len() * stride];
            let mut count = 0;
            for size in sizes {
                let row = &mut rows[count * stride..][..stride];
                count += usize::from(write_row(font, *size, row, (&mut scratch.0, &mut scratch.1)));
            }
            rows.truncate(count * stride);
            rows
        };
        let running: Vec<_> =
            sizes.chunks(share).map(|sizes| scope.spawn(move || work(sizes))).collect();
        running.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
    });
    assert!(made.len() % stride == 0 && made.len() <= sizes.len() * stride, "whole rows");
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A font read has the advances of every size, its own rows as they were, and is read the
    /// same again; Arial at 33 pixels keeps its table's and 36, which has no row, gets one near
    /// the rounded advances.
    #[test]
    fn a_font_read_has_every_size() {
        let Some(path) = platform::font_file("Arial", false) else { return };
        let Some(bytes) = std::fs::read(&path).ok().filter(|b| Font::parse(b).is_ok()) else {
            return;
        };
        let (own, whole) = (Font::parse(&bytes).unwrap(), read(&path).unwrap());
        let font = Font::parse(&whole).unwrap();
        if own.device_table().is_none() {
            return;
        }
        assert!(SIZES.into_iter().all(|size| font.has_device_row(size)), "every size");
        assert_eq!(read(&path).unwrap(), whole, "kept");
        for c in ' '..='~' {
            let glyph = font.glyph(c);
            let [kept, exact] = [own.advances(33.0).of(glyph), own.advances(36.0).of(glyph)];
            assert!((font.advances(33.0).of(glyph) - kept).abs() < 0.5, "{c} at 33");
            assert!((font.advances(36.0).of(glyph) - exact).abs() <= 3.0, "{c} at 36");
        }
    }
}
