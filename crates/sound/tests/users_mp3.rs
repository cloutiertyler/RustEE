//! Reads every MP3 under the user's `game` (git-ignored: the menus' music, and the campaigns'
//! and the lobby's voices), if present: each decodes whole, its frames all MPEG-1 Layer III
//! at one rate, its samples audible and its length that of the file's bits at its bit rate.
//! Nothing is saved. `dump` prints the first frames of three, for comparing with FFmpeg's.

fn mp3_files() -> Vec<std::path::PathBuf> {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game");
    let mut found = Vec::new();
    let mut folders = vec![root];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        for path in entries.flatten().map(|e| e.path()) {
            if path.is_dir() {
                // The user's installs hold copies of the game: skip the downloads' trees.
                if !path.ends_with("external") {
                    folders.push(path);
                }
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp3")) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// The parts [`every_mp3_decodes`] is cut into, each a test, so that they run side by side.
const PARTS: usize = 8;

/// Every file is in one part, which holds each eighth of them from its own number on.
macro_rules! every_mp3_decodes {
    ($($name:ident: $part:literal),* $(,)?) => {
        $(#[test]
        fn $name() {
            every_mp3_decodes($part);
        })*
        const _: () = assert!([$($part),*].len() == PARTS, "a test for every part");
    };
}

every_mp3_decodes! {
    every_mp3_decodes_0: 0,
    every_mp3_decodes_1: 1,
    every_mp3_decodes_2: 2,
    every_mp3_decodes_3: 3,
    every_mp3_decodes_4: 4,
    every_mp3_decodes_5: 5,
    every_mp3_decodes_6: 6,
    every_mp3_decodes_7: 7,
}

fn every_mp3_decodes(part: usize) {
    assert!(part < PARTS, "a part");
    let files: Vec<_> = mp3_files().into_iter().skip(part).step_by(PARTS).collect();
    if files.is_empty() {
        eprintln!("no mp3 under game; skipping");
        return;
    }
    let mut seconds = 0.0f64;
    for path in &files {
        let bytes = std::fs::read(path).unwrap();
        let (mut count, mut peak, mut rate) = (0u32, 0u16, 0u32);
        let frames = sound::mp3::frames(&bytes, |pcm, info| {
            count += 1;
            rate = info.rate;
            peak = peak.max(pcm.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0));
        })
        .unwrap_or_else(|e| panic!("{}: {e:?}", path.display()));
        assert_eq!(frames, count);
        assert!(frames >= 3, "{}: some frames ({frames})", path.display());
        assert!(rate == 44_100 || rate == 48_000, "{}: a rate ({rate})", path.display());
        seconds += f64::from(frames) * 1152.0 / f64::from(rate);
        assert!(peak > 100, "{}: audible ({peak})", path.display());
    }
    eprintln!("{} mp3 files, {seconds:.0} seconds", files.len());
}

#[test]
#[ignore = "prints for comparison"]
fn dump() {
    for name in ["eeintro.mp3", "siege.mp3", "een1ve1s_greek9_35.mp3"] {
        let Some(path) = mp3_files().into_iter().find(|p| p.ends_with(name)) else { continue };
        let bytes = std::fs::read(path).unwrap();
        let mut samples = Vec::new();
        let _ = sound::mp3::frames(&bytes, |pcm, _| {
            if samples.len() < 1152 * 2 * 60 {
                samples.extend_from_slice(pcm);
            }
        });
        let hex: String = samples.iter().map(|s| format!("{:04x}", *s as u16)).collect();
        println!("PCM {name} {hex}");
    }
}
