//! A saved game keeps its players' names and civilizations' names (the text the unit panel's
//! "Civ Name" and the status box show). The original's saved game holds them in each player's
//! record (the civilization's name, written twice: `scenario::players_fields`' field 17), so a
//! campaign game saved after `EEWorld::SetUpGame` renamed the person's civilization
//! (`campaign_progress::Game::civilization_name`) loads back with the new name. The port's
//! own save (`game::save`) is the simulation's state and holds no text, so the app wraps it:
//! [`MAGIC`], the number of labelled slots (`u8`), then for each its slot (`u8`) and its two
//! strings, each a `u8` length and that many bytes, then the save itself. A file without the
//! wrapper is a save from before it and loads with the labels as they are **[port]**.

use crate::sim::Labels;

/// The wrapper's first four bytes.
pub const MAGIC: [u8; 4] = *b"EELB";
/// The longest text kept: a length in one byte.
const TEXT_BYTES_MAX: usize = 255;

/// `save` with `labels` in front of it.
pub fn wrap(labels: &Labels, save: &[u8]) -> Vec<u8> {
    assert!(labels.len() <= 255, "a count in one byte");
    assert!(!save.is_empty(), "something saved");
    let mut out = MAGIC.to_vec();
    out.push(u8::try_from(labels.len()).unwrap_or(u8::MAX));
    for (slot, (name, civilization)) in labels {
        out.push(*slot);
        for text in [name, civilization] {
            let bytes = &text.as_bytes()[..text.len().min(TEXT_BYTES_MAX)];
            // A cut never splits a character: it is cut at a boundary.
            let bytes = String::from_utf8_lossy(bytes).into_owned();
            let bytes = bytes.trim_end_matches('\u{fffd}').as_bytes();
            out.push(u8::try_from(bytes.len()).unwrap_or(u8::MAX));
            out.extend_from_slice(bytes);
        }
    }
    out.extend_from_slice(save);
    assert!(out.starts_with(&MAGIC), "the wrapper's head");
    out
}

/// The labels and the save inside a file, past the saved groups in front of them
/// (`crate::control_groups::split`), or `None` labels and the file whole when it has no
/// wrapper; `Err` when the wrapper is cut short.
pub fn unwrap(file: &[u8]) -> Result<(Option<Labels>, &[u8]), String> {
    let (_, file) = crate::control_groups::split(file)?;
    let Some(rest) = file.strip_prefix(&MAGIC) else { return Ok((None, file)) };
    let cut = || "the saved names are cut short".to_string();
    let (count, mut rest) = rest.split_first().ok_or_else(cut)?;
    let mut labels = Labels::new();
    for _ in 0..*count {
        let (slot, after) = rest.split_first().ok_or_else(cut)?;
        rest = after;
        let mut texts = [String::new(), String::new()];
        for text in &mut texts {
            let (length, after) = rest.split_first().ok_or_else(cut)?;
            let bytes = after.get(..usize::from(*length)).ok_or_else(cut)?;
            *text = String::from_utf8_lossy(bytes).into_owned();
            rest = &after[usize::from(*length)..];
        }
        let [name, civilization] = texts;
        labels.insert(*slot, (name, civilization));
    }
    assert!(labels.len() <= usize::from(*count), "no more than counted");
    assert!(file.len() > rest.len(), "the wrapper was taken off");
    Ok((Some(labels), rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that a wrapped save gives back its labels and its bytes, that a file without the
    /// wrapper passes through whole, and that a cut wrapper is an error.
    #[test]
    fn labels_ride_in_front_of_a_save() {
        let mut labels = Labels::new();
        labels.insert(1, (String::new(), "British".to_string()));
        labels.insert(2, ("Napoleon".to_string(), "French".to_string()));
        let wrapped = wrap(&labels, b"EEGMrest");
        let (back, save) = unwrap(&wrapped).unwrap();
        assert_eq!(back, Some(labels));
        assert_eq!(save, b"EEGMrest");
        assert_eq!(unwrap(b"EEGMrest").unwrap(), (None, &b"EEGMrest"[..]));
        assert!(unwrap(&wrapped[..8]).is_err());
    }

    /// A xorshift64* generator: one seed, one sequence.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }
        fn below(&mut self, limit: u64) -> u64 {
            (self.next() >> 20) % limit
        }
    }

    /// Long and multi-byte names are cut at a character boundary, at most 255 bytes, and what
    /// is kept is a prefix of the text; every slot of a full table (all 256 slots) survives
    /// the wrapper.
    #[test]
    fn long_names_are_cut_whole() {
        let emoji = "\u{1f600}".repeat(100);
        let accents = "\u{e9}".repeat(300);
        let mut labels = Labels::new();
        labels.insert(0, (emoji.clone(), accents.clone()));
        let wrapped = wrap(&labels, b"save");
        let (back, rest) = unwrap(&wrapped).unwrap();
        assert_eq!(rest, b"save");
        let (name, civilization) = back.unwrap().remove(&0).unwrap();
        assert!(name.len() <= 255 && emoji.starts_with(&name) && name.len() == 252);
        assert!(civilization.len() <= 255 && accents.starts_with(&civilization));
        assert_eq!(civilization.len(), 254);
    }

    /// A table with a label in every slot a byte names round trips (the count is one byte, so
    /// 256 slots is the most; the count byte holds 255 and the wrapper's assert is the limit).
    #[test]
    fn every_slot_round_trips() {
        let mut labels = Labels::new();
        for slot in 0..=254u8 {
            labels.insert(slot, (format!("name {slot}"), format!("civ {slot}")));
        }
        let wrapped = wrap(&labels, b"x");
        let (back, rest) = unwrap(&wrapped).unwrap();
        assert_eq!((back.as_ref(), rest), (Some(&labels), &b"x"[..]));
    }

    /// Any bytes after the wrapper's magic (random, cut anywhere, counts that claim more than
    /// is there) give labels or an error, never a panic, and a prefix of a good wrapper is an
    /// error.
    #[test]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        reason = "a test generator's numbers"
    )]
    fn damaged_wrappers_are_errors() {
        let mut rng = Rng(0x1ab0_0001);
        for _ in 0..3000 {
            let mut file = MAGIC.to_vec();
            for _ in 0..rng.below(60) {
                file.push(if rng.below(3) == 0 { 0xff } else { rng.next() as u8 });
            }
            let result = unwrap(&file);
            assert!(result.is_ok() || result.is_err());
        }
        let mut labels = Labels::new();
        labels.insert(3, ("Napoleon".into(), "French".into()));
        let good = wrap(&labels, b"S");
        for cut in MAGIC.len()..good.len() - 1 {
            assert!(unwrap(&good[..cut]).is_err(), "cut at {cut}");
        }
        assert_eq!(unwrap(b"EEL").unwrap(), (None, &b"EEL"[..]), "less than the magic");
        assert!(unwrap(&MAGIC).is_err(), "a magic and no count");
    }
}
