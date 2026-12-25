//! Malformed sound files: seeded noise, mutants and cut copies of the user's real WAVs and
//! DirectMusic files (`game/`, skipped when absent) and of a synthetic WAV. Every input must
//! come back as `Err` (or `None`) or as something that reads and plays end to end: the mixer
//! mixes a damaged WAV, the collection reads every wave and region, the style every pattern, and
//! the performance renders a damaged song. None may panic.

#[path = "../../lockstep/src/fuzz.rs"]
mod fuzz;

use sound::{Mixer, Wav, dls::Collection, performance::Song, segment::Segment, style::Style};
use std::{fs, path::PathBuf};

const SEEDS: u32 = 4000;

fn game(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game").join(path)
}

fn music(extension: &str, smallest: bool) -> Option<Vec<u8>> {
    let mut paths: Vec<PathBuf> = fs::read_dir(game("installed/Empire Earth/Data/Music"))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension)))
        .collect();
    paths.sort_by_key(|p| fs::metadata(p).map_or(u64::MAX, |m| m.len()));
    let path = if smallest { paths.first() } else { paths.last() };
    fs::read(path?).ok()
}

fn wav(bits: u16, channels: u16, frames: usize) -> Vec<u8> {
    let width = usize::from(bits / 8) * usize::from(channels);
    let data_bytes = frames * width;
    let mut out = b"RIFF".to_vec();
    out.extend(u32::try_from(36 + data_bytes).unwrap().to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0");
    out.extend(channels.to_le_bytes());
    out.extend(22_050u32.to_le_bytes());
    out.extend(u32::try_from(22_050 * width).unwrap().to_le_bytes());
    out.extend(u16::try_from(width).unwrap().to_le_bytes());
    out.extend(bits.to_le_bytes());
    out.extend(b"data");
    out.extend(u32::try_from(data_bytes).unwrap().to_le_bytes());
    out.extend((0..data_bytes).map(|i| u8::try_from(i * 7 % 251).unwrap()));
    out
}

fn real_wavs(count: usize) -> Vec<Vec<u8>> {
    let mut paths: Vec<PathBuf> = fs::read_dir(game("data/sounds"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    paths.sort();
    let step = (paths.len() / count).max(1);
    paths
        .iter()
        .step_by(step)
        .take(count)
        .filter_map(|p| fs::read(p).ok())
        .filter(|b| b.len() < 1 << 18)
        .collect()
}

fn play(bytes: &[u8]) {
    let Ok(wav) = Wav::parse(bytes) else { return };
    let frames = wav.frames();
    for frame in [0, 1, frames / 2, frames.saturating_sub(1), frames, frames.wrapping_add(7)] {
        let _ = (wav.sample(frame), wav.sample_pair(frame));
    }
    let mut mixer = Mixer::new(44_100);
    if mixer.play(wav, 200) {
        let mut out = vec![0i16; 2 * 1024];
        for _ in 0..8 {
            mixer.mix(&mut out);
        }
    }
}

#[test]
fn damaged_wavs_never_panic() {
    let mut corpus = vec![wav(16, 1, 300), wav(8, 2, 100), wav(16, 2, 5)];
    corpus.extend(real_wavs(16));
    fuzz::cases("wav", SEEDS, &corpus, play);
}

fn read_collection(bytes: &[u8]) {
    let Ok(collection) = Collection::parse(bytes) else { return };
    let waves = collection.waves().min(64);
    for index in (0..waves).chain([collection.waves(), u32::MAX]) {
        let _ = collection.wave(index).map(|w| w.frames());
    }
    for (patch, _) in collection.instruments().take(32) {
        let Some(instrument) = collection.find(patch) else { continue };
        for (key, velocity) in [(0u8, 0u8), (60, 100), (127, 127)] {
            let _ = collection.region(instrument, key, velocity);
        }
    }
}

#[test]
fn damaged_collections_never_panic() {
    let corpus: Vec<Vec<u8>> = music("dls", true).into_iter().collect();
    if corpus.is_empty() {
        eprintln!("no game music; fuzzing noise only");
    }
    fuzz::cases("dls", 1200, &corpus, read_collection);
}

fn read_style(bytes: &[u8]) {
    let _ = sound::style::is_style(bytes);
    let Ok(style) = Style::parse(bytes) else { return };
    for pattern in style.patterns().take(64) {
        let _ = pattern.ticks();
        for reference in pattern.references().take(8) {
            let Some(part) = style.part(&reference.part) else { continue };
            for note in (0..part.note_count()).take(32) {
                let _ = part.note(note);
            }
            for curve in (0..part.curve_count()).take(32) {
                let _ = part.curve(curve);
            }
        }
    }
}

#[test]
fn damaged_styles_never_panic() {
    let corpus: Vec<Vec<u8>> = music("sty", true).into_iter().collect();
    fuzz::cases("style", 2500, &corpus, read_style);
}

/// Renders a little of a song: a performance walks segment, style and collection together.
fn render(song: &Song<'_>) {
    let mut performance = sound::performance::Performance::new(song, 22_050, 3);
    performance.set_intensity(1);
    let mut out = vec![0i16; 2 * 2048];
    for _ in 0..4 {
        performance.render(song, &mut out);
    }
    performance.set_intensity(3);
    performance.fade_to(0.5, 100);
    performance.render(song, &mut out);
    performance.stop();
}

#[test]
fn damaged_songs_never_panic() {
    let Some(segment) = music("sgt", true) else {
        eprintln!("no game music; skipping");
        return;
    };
    let (Some(style), Some(dls)) = (music("sty", true), music("dls", true)) else { return };
    // The style and the collection that go with the segment are looked up by name in the game;
    // here the smallest of each stand in, which is enough to render something or refuse.
    let parsed = Segment::parse(&segment).is_ok();
    assert!(parsed, "a real segment");
    fuzz::cases("segment", 3000, std::slice::from_ref(&segment), |bytes| {
        if let Ok(song) = Song::parse(bytes, &style, &dls) {
            render(&song);
        }
    });
    fuzz::cases("style in a song", 120, std::slice::from_ref(&style), |bytes| {
        if let Ok(song) = Song::parse(&segment, bytes, &dls) {
            render(&song);
        }
    });
    fuzz::cases("collection in a song", 40, std::slice::from_ref(&dls), |bytes| {
        if let Ok(song) = Song::parse(&segment, &style, bytes) {
            render(&song);
        }
    });
}
