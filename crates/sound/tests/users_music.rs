//! Reads every DirectMusic file in the user's `game/installed/Empire Earth/Data/Music`
//! (git-ignored), if present: each segment, style and collection parses; each segment's style
//! and collection are found by the names it gives; and each song's first seconds render to a
//! buffer, the same samples twice from one seed, with sound in them. A few renders are written as
//! WAVs to `game/music-check/` for listening. Nothing else is saved.

use std::path::{Path, PathBuf};

const FOLDER: &str = "../../game/installed/Empire Earth/Data/Music";
const RATE: u32 = 44_100;

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(FOLDER)
}

/// The file in `folder` named `name` (UTF-16, as the files name each other), ignoring case.
fn named(folder: &Path, utf16: &[u8]) -> Option<PathBuf> {
    let entries = std::fs::read_dir(folder).ok()?;
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    paths.into_iter().find(|p| {
        p.file_name().and_then(|n| n.to_str()).is_some_and(|n| sound::riff::name_is(utf16, n))
    })
}

fn render(song: &sound::performance::Song<'_>, seconds: u32, seed: u32) -> Vec<i16> {
    let mut performance = sound::performance::Performance::new(song, RATE, seed);
    performance.set_intensity(1);
    let mut out = vec![0i16; (RATE * seconds * 2) as usize];
    // In pieces the size the speaker asks for, so that the block edges are exercised.
    for piece in out.chunks_mut(1470 * 2) {
        performance.render(song, piece);
    }
    out
}

fn write_wav(path: &Path, samples: &[i16]) {
    let data = u32::try_from(samples.len() * 2).unwrap();
    let mut bytes = Vec::with_capacity(44 + samples.len() * 2);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    bytes.extend_from_slice(&RATE.to_le_bytes());
    bytes.extend_from_slice(&(RATE * 4).to_le_bytes());
    bytes.extend_from_slice(b"\x04\0\x10\0data");
    bytes.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

/// The system's General MIDI set (`crates/app/src/game_music.rs`).
const GENERAL_SETS: [&str; 2] = [
    "C:\\Windows\\System32\\drivers\\gm.dls",
    "/System/Library/Components/CoreAudio.component/Contents/Resources/gs_instruments.dls",
];

#[test]
fn every_song_reads_and_renders() {
    let folder = folder();
    let Ok(entries) = std::fs::read_dir(&folder) else {
        eprintln!("no game music; skipping");
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    let extension = |p: &Path, e: &str| p.extension().is_some_and(|x| x.eq_ignore_ascii_case(e));
    for path in paths.iter().filter(|p| extension(p, "sty")) {
        let bytes = std::fs::read(path).unwrap();
        let style = sound::style::Style::parse(&bytes).unwrap();
        let patterns = style.patterns().count();
        assert!(patterns > 40, "{}: {patterns} patterns", path.display());
    }
    for path in paths.iter().filter(|p| extension(p, "dls")) {
        let bytes = std::fs::read(path).unwrap();
        let collection = sound::dls::Collection::parse(&bytes).unwrap();
        assert!(collection.instruments().count() >= 9, "{}: instruments", path.display());
        let waves = (0..collection.waves()).filter(|w| collection.wave(*w).is_some()).count();
        assert_eq!(
            u32::try_from(waves).unwrap(),
            collection.waves(),
            "{}: every wave reads",
            path.display()
        );
    }
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/music-check");
    let general = GENERAL_SETS.iter().find_map(|p| std::fs::read(p).ok());
    if general.is_none() {
        eprintln!("no General MIDI set on this machine; its channels are not checked");
    }
    let segments: Vec<&PathBuf> = paths.iter().filter(|p| extension(p, "sgt")).collect();
    assert_eq!(segments.len(), 8, "the game's eight songs");
    for path in segments {
        let segment_bytes = std::fs::read(path).unwrap();
        let segment = sound::segment::Segment::parse(&segment_bytes).unwrap();
        let style_path = named(&folder, segment.style).expect("the style it names");
        let dls_path = named(&folder, segment.band.collection().unwrap()).expect("its collection");
        let (style, dls) = (std::fs::read(style_path).unwrap(), std::fs::read(dls_path).unwrap());
        let song = sound::performance::Song::parse(&segment_bytes, &style, &dls).unwrap();
        let first = render(&song, 6, 1);
        assert_eq!(first, render(&song, 6, 1), "{}: one seed, one render", path.display());
        let loud = first.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        assert!(loud > 1000, "{}: sound in the first seconds ({loud})", path.display());
        let clipped = first.iter().filter(|s| s.unsigned_abs() >= 32_767).count();
        eprintln!("{}: peak {loud}, {clipped} clipped", path.display());
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        if stem.eq_ignore_ascii_case("Pawns") {
            // At groove level 2 the original plays Pawns' twelve-measure pattern (as measured
            // by another reimplementation against DirectMusic), the longest that fits.
            let mut performance = sound::performance::Performance::new(&song, RATE, 1);
            performance.set_intensity(1);
            performance.render(&song, &mut [0i16; 64]);
            let pattern = performance.pattern().and_then(|n| song.style.patterns().nth(n.into()));
            assert_eq!(pattern.map(|p| p.measures), Some(12), "Pawns opens on twelve measures");
        }
        let whole = general.as_ref().map_or(song, |set| song.with_general(set));
        if general.is_some() {
            // Every entry that asks for the set finds its instrument there.
            for entry in song.segment.band.instruments().filter(|e| !e.referenced) {
                let Some(patch) = entry.patch else { continue };
                let set = whole.sets.of(true).expect("the set");
                let found = set.find(sound::dls::Patch::of_band(patch));
                assert!(found.is_some(), "{stem}: channel {}'s patch {patch:#x}", entry.channel);
            }
        }
        let minute = render(&whole, 60, 1);
        if general.is_some() && ["Balance", "Pawns"].iter().any(|n| stem.eq_ignore_ascii_case(n)) {
            assert_ne!(minute, render(&song, 60, 1), "{stem}: the General MIDI channels sound");
        }
        if std::fs::create_dir_all(&out).is_ok() {
            write_wav(&out.join(format!("{stem}.wav")), &minute);
        }
    }
}
