//! Reads every WAV in the user's `game/data/sounds` (git-ignored), if present: each parses, has
//! frames, and mixes to its end at 44,100 Hz, freeing its voice. Nothing is saved.

#[test]
fn every_sound_reads_and_mixes() {
    let folder =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/sounds");
    let Ok(entries) = std::fs::read_dir(&folder) else {
        eprintln!("no game/data/sounds; skipping");
        return;
    };
    let mut paths: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav")))
        .collect();
    paths.sort();
    let mut seconds = 0.0f64;
    for path in &paths {
        let bytes = std::fs::read(path).unwrap();
        let wav = sound::Wav::parse(&bytes).unwrap_or_else(|e| panic!("{}: {e:?}", path.display()));
        assert!(wav.frames() > 0, "{}: has sound", path.display());
        seconds += f64::from(wav.frames()) / f64::from(wav.rate);
        let mut mixer = sound::Mixer::new(44_100);
        assert!(mixer.play(wav, 200));
        let mut out = vec![0i16; 2 * 4096];
        let rounds = (u64::from(wav.frames()) * 44_100 / u64::from(wav.rate)) / 4096 + 2;
        for _ in 0..rounds {
            mixer.mix(&mut out);
        }
        assert_eq!(mixer.playing(), 0, "{}: plays to its end", path.display());
    }
    eprintln!("{} sounds, {seconds:.0} seconds", paths.len());
    assert!(paths.len() > 500, "the game's sounds");
}
