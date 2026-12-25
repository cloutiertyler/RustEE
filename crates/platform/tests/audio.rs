//! Opens the system's sound output and pushes a quarter second of silence (so nothing is heard):
//! the output takes whole frames, and its own thread drains the queue as it plays.

#[test]
fn the_output_drains_what_is_pushed() {
    let Ok(mut audio) = platform::Audio::open(44_100) else {
        eprintln!("no sound output here; skipping");
        return;
    };
    let silence = vec![0i16; 2 * 11_025];
    let taken = audio.push(&silence);
    assert_eq!(taken, silence.len(), "a quarter second fits");
    assert_eq!(audio.push(&[0i16; 3]), 2, "only whole frames");
    let before = audio.queued();
    std::thread::sleep(std::time::Duration::from_millis(150));
    let after = audio.queued();
    eprintln!("queued {before} then {after}");
    assert!(after < before, "the output plays what it is given");
}

/// The output plays at the rate it was opened at: a second of silence pushed, the samples it
/// takes over 400 ms of the platform's clock are about 400 ms of frames (within a few of its
/// buffers either way, which it takes whole).
#[test]
fn the_output_plays_at_its_rate() {
    const RATE: u32 = 48_000;
    let Ok(mut audio) = platform::Audio::open(RATE) else {
        eprintln!("no sound output here; skipping");
        return;
    };
    let clock = platform::Clock::start().expect("a clock");
    let second = vec![0i16; 2 * RATE as usize];
    assert_eq!(audio.push(&second), second.len(), "a second fits");
    // The buffers already in flight played silence first; start counting once one has taken.
    let mut waited = 0;
    while audio.queued() == second.len() && waited < 100 {
        std::thread::sleep(std::time::Duration::from_millis(2));
        waited += 1;
    }
    let (start, before) = (clock.nanoseconds(), audio.queued());
    std::thread::sleep(std::time::Duration::from_millis(400));
    let (end, after) = (clock.nanoseconds(), audio.queued());
    let played = (before - after) as f64 / 2.0 / f64::from(RATE);
    let elapsed = (end - start) as f64 / 1.0e9;
    eprintln!("played {played:.3} s of samples in {elapsed:.3} s");
    assert!(before > after, "it took samples");
    assert!((played - elapsed).abs() < 0.12, "{played} s played in {elapsed} s");
}
