//! The voices a scenario's triggers speak: the sound files its media effects name (a message's
//! voice, media kind 2, and a played sound, kind 0, both `Sounds\<+0xa0>`), found where the
//! campaign keeps them, decoded, and added to the speaker's bank as WAVs under the names the
//! effects use.
//!
//! The original plays `Sounds\` plus the effect's file name (`FUN_0064e711` for a message,
//! through `Empire_Earth_cpp_00534d85`) and shows the message for the voice's length plus
//! 300 ms (`SESoundManager::GetTotalPlayTimeInMilli`). A campaign's sounds come out of its
//! archive with the archive's prefix (`een1ve1s_british11_45.mp3` for `British11_45.mp3`), into
//! the `sounds` folder beside the scenario's; the campaigns' voices are MP3s, which
//! `crate::mp3_voice` decodes.

use std::collections::{BTreeMap, BTreeSet};

/// Bytes of a WAV file's header as [`wav_of`] writes it.
const WAV_HEADER_BYTES: usize = 44;
/// The largest sound file read (voices are well under a megabyte).
const FILE_BYTES_MAX: u64 = 16 << 20;
const _: () = assert!(WAV_HEADER_BYTES == 44 && FILE_BYTES_MAX > 0);

/// A file of `folder` whose name is `name` or ends with `_` and `name`, ignoring case.
pub fn find(folder: &std::path::Path, name: &str) -> Option<std::path::PathBuf> {
    let wanted = name.to_lowercase();
    let suffix = format!("_{wanted}");
    assert!(suffix.len() == wanted.len() + 1, "the name after its prefix's underscore");
    let mut entries: Vec<_> = std::fs::read_dir(folder).ok()?.flatten().map(|e| e.path()).collect();
    entries.sort();
    let found = entries.into_iter().find(|path| {
        let file = path.file_name().map(|f| f.to_string_lossy().to_lowercase());
        file.is_some_and(|f| f == wanted || f.ends_with(&suffix))
    });
    assert!(!name.is_empty(), "a sound has a name");
    assert!(found.as_ref().is_none_or(|p| p.starts_with(folder)), "inside the folder");
    found
}

/// Signed 16-bit stereo `samples` at `rate` as a WAV file's bytes.
pub fn wav_of(samples: &[i16], rate: u32) -> Vec<u8> {
    assert!(samples.len() % 2 == 0, "whole stereo frames");
    let data = u32::try_from(samples.len() * 2).expect("a sound under four gigabytes");
    let mut bytes = Vec::with_capacity(WAV_HEADER_BYTES + samples.len() * 2);
    assert!(rate > 0, "a rate");
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * 4).to_le_bytes());
    bytes.extend_from_slice(&4u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    samples.iter().for_each(|s| bytes.extend_from_slice(&s.to_le_bytes()));
    assert_eq!(bytes.len(), WAV_HEADER_BYTES + samples.len() * 2, "a header and the data");
    bytes
}

/// The files `EELoadSound` (00534d85) tries for `name`, in order: itself when it ends in `.wav`
/// or `.mp3` (whatever the case) after at least one character, else the name with `.wav` added,
/// then with `.mp3`.
fn tried(name: &str) -> Vec<String> {
    let ending = name.len().checked_sub(4).filter(|at| *at > 0).and_then(|at| name.get(at..));
    let known = |e: &str| e.eq_ignore_ascii_case(".wav") || e.eq_ignore_ascii_case(".mp3");
    let names = if ending.is_some_and(known) {
        vec![name.to_owned()]
    } else {
        vec![format!("{name}.wav"), format!("{name}.mp3")]
    };
    assert!(names.iter().all(|n| n.starts_with(name)), "the name, or it and an extension");
    assert!(!names.is_empty() && names.len() <= 2, "one name or two");
    names
}

/// The sound file `name` as a WAV and its length in milliseconds: from the campaign's
/// `sounds` folder beside the scenario's folder, else the game's `Sounds`; an MP3 decoded.
fn load_one(
    root: &std::path::Path,
    scenario: &std::path::Path,
    name: &str,
) -> Option<(Vec<u8>, u64)> {
    let campaign = scenario.parent().and_then(std::path::Path::parent).map(|c| c.join("sounds"));
    let folders: Vec<_> = campaign.into_iter().chain([root.join("game/data/sounds")]).collect();
    let names = tried(name);
    let path = names.iter().find_map(|n| folders.iter().find_map(|folder| find(folder, n)))?;
    assert!(path.is_file() || !path.exists(), "a file, not a folder");
    let size = std::fs::metadata(&path).ok()?.len();
    if size > FILE_BYTES_MAX {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    let rate = crate::speaker::RATE;
    let wav = if sound::Wav::parse(&bytes).is_ok() {
        bytes
    } else {
        wav_of(&crate::mp3_voice::decode_sound(&bytes, rate)?, rate)
    };
    let parsed = sound::Wav::parse(&wav).ok()?;
    assert!(parsed.rate > 0, "a sound at a rate");
    assert!(path.starts_with(root) || path.is_absolute() || path.exists(), "a file found");
    let frames = u64::from(parsed.frames());
    let length_ms = frames * 1000 / u64::from(parsed.rate.max(1));
    assert!(length_ms < 3_600_000, "a voice under an hour");
    Some((wav, length_ms))
}

/// Every sound `names` names that can be found and read, for the scenario at `scenario`: the
/// bank's entries, and each one's length in milliseconds.
pub fn load(
    root: &std::path::Path,
    scenario: &std::path::Path,
    names: &BTreeSet<String>,
) -> (crate::speaker::Bank, BTreeMap<String, u64>) {
    assert!(names.iter().all(|n| !n.is_empty()), "named sounds");
    assert!(names.len() < 1 << 12, "a scenario's sounds");
    let (mut bank, mut lengths) = (Vec::new(), BTreeMap::new());
    for name in names {
        if let Some((wav, length_ms)) = load_one(root, scenario, name) {
            bank.push((name.clone(), wav));
            lengths.insert(name.clone(), length_ms);
        }
    }
    assert_eq!(bank.len(), lengths.len(), "a length a voice");
    assert!(bank.iter().all(|(n, _)| names.contains(n)), "only the names asked for");
    (bank, lengths)
}

#[cfg(test)]
mod tests {
    /// Waterloo's opening voice, "British11_45.mp3", is the campaign's
    /// `een1ve1s_british11_45.mp3`: found, decoded to a WAV at the speaker's rate, and some
    /// seconds long. A name nothing matches is left out.
    #[test]
    fn waterloos_voices_are_found_and_decoded() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario = root.join(crate::triggers::WATERLOO);
        if !scenario.exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let names = ["British11_45.mp3", "nothing.mp3"].map(String::from).into_iter().collect();
        let (bank, lengths) = super::load(&root, &scenario, &names);
        assert_eq!(bank.len(), 1, "the voice, not the missing name");
        let wav = sound::Wav::parse(&bank[0].1).expect("a WAV");
        assert_eq!(wav.rate, crate::speaker::RATE, "at the speaker's rate");
        let length = lengths["British11_45.mp3"];
        assert!((2_000..120_000).contains(&length), "a spoken line: {length} ms");
    }

    /// A name with either sound extension is the one file tried; any other name, a bare
    /// extension among them, is tried as a WAV and then as an MP3.
    #[test]
    fn a_name_without_an_extension_is_tried_with_each() {
        assert_eq!(super::tried("British11_45.MP3"), ["British11_45.MP3"]);
        assert_eq!(super::tried("a.wav"), ["a.wav"]);
        assert_eq!(super::tried("horn"), ["horn.wav", "horn.mp3"]);
        assert_eq!(super::tried(".wav"), [".wav.wav", ".wav.mp3"], "four characters alone");
        assert_eq!(super::tried("horn.ogg"), ["horn.ogg.wav", "horn.ogg.mp3"]);
    }

    /// A WAV made from samples reads back with their frames and rate.
    #[test]
    fn samples_make_a_wav() {
        let wav = super::wav_of(&[0, 0, 100, -100, 7, 7], 22_050);
        let parsed = sound::Wav::parse(&wav).expect("a WAV");
        assert_eq!((parsed.frames(), parsed.rate), (3, 22_050));
    }
}
