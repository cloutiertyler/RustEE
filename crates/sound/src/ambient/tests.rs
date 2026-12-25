extern crate std;
use super::{Ambience, Census, Output, Record};
use crate::placement::{pan_value, pitch_value, volume_of};
use crate::random::Random;
use crate::{Cue, Handle, Mixer, Wav};
use std::vec::Vec;

/// Records what the manager asks for, and plays it on a real mixer for its handles.
struct Recorder<'a> {
    mixer: Mixer<'a>,
    wav: Wav<'a>,
    heard: Vec<(char, u16, u32)>,
    cues: Vec<Cue>,
}

impl Output for Recorder<'_> {
    fn start(&mut self, sound: u16, cue: Cue) -> Option<Handle> {
        self.heard.push(('+', sound, cue.volume));
        self.cues.push(cue);
        self.mixer.start(self.wav, cue)
    }
    fn set(&mut self, handle: Handle, volume: u32) -> bool {
        self.heard.push(('~', 0, volume));
        self.mixer.set(handle, volume, 0)
    }
    fn stop(&mut self, handle: Handle) {
        self.heard.push(('-', 0, 0));
        self.mixer.stop(handle);
    }
}

fn record(sound: u16, maximum: f32, chance: f32, seconds: u32) -> Record {
    Record {
        sound,
        volume_maximum: maximum,
        volume_start: 0.05,
        fade_in: 1.5,
        fade_out: 0.5,
        chance,
        interval_milliseconds: seconds * 1000,
        looping: true,
    }
}

fn ambience() -> Ambience {
    let mut made = Ambience::new(1);
    assert!(made.set_record(1, record(391, 0.25, 1.0, 0)), "day town");
    assert!(made.set_record(3, record(392, 0.13, 1.0, 0)), "ocean");
    assert!(made.set_record(13, record(482, 0.04, 0.06, 12)), "daytime");
    assert!(made.set_record(11, record(430, 0.2, 1.0, 9)), "crow, always when due");
    assert!(!made.set_record(-1, record(0, 0.0, 0.0, 0)), "the placeholder");
    made
}

fn with_recorder<T>(test: impl FnOnce(&mut Recorder<'_>) -> T) -> T {
    let mut buffer = [0u8; 2000];
    let length = crate::tests::wav(&[150; 1900], 22_050, &mut buffer);
    let wav = Wav::parse(&buffer[..length]).unwrap();
    let mut out = Recorder { mixer: Mixer::new(22_050), wav, heard: Vec::new(), cues: Vec::new() };
    test(&mut out)
}

/// A fixed sequence by day: a busy town fades in from its start volume by its factor up to
/// start plus 0.02 a citizen; farms bring a crow at once and not again within its interval;
/// the daytime bed fills the air until water covers the screen, when the ocean takes over and
/// the daytime bed fades out and stops. One seed gives one sequence.
#[test]
fn a_day_in_sequence() {
    let run = || {
        with_recorder(|out| {
            let mut manager = ambience();
            let town = Census { citizens: 5, farms: 1, tiles: 100, ..Census::default() };
            let calls: u32 = (0..4).map(|f| manager.update(&town, 0.35, f * 100, out)).sum();
            assert_eq!(calls, 1, "one crow: its interval holds the rest");
            assert!((manager.target(1) - 0.15).abs() < 1.0e-6, "start plus five citizens");
            assert_eq!(manager.target(13), 0.04, "the daytime bed by day");
            let sea = Census { tiles: 100, water_eighths: 8 * 80, ..Census::default() };
            for frame in 4..12 {
                manager.update(&sea, 0.35, frame * 100, out);
            }
            assert_eq!(manager.target(3), 0.13, "the ocean");
            assert_eq!(manager.target(13), 0.0, "covers the daytime");
            out.heard.clone()
        })
    };
    let heard = run();
    let town: Vec<u32> =
        heard.iter().filter(|h| h.1 == 391 || h.0 == '~').map(|h| h.2).take(3).collect();
    assert_eq!(town[0], 13, "the town starts at 0.05 of full");
    assert!(heard.iter().any(|h| (h.0, h.1) == ('+', 430)), "the crow called");
    assert!(heard.iter().any(|h| h.0 == '-'), "a bed faded out and stopped");
    assert_eq!(run(), heard, "one seed, one sequence");
}

/// The crow's draws come in the original's order (`FUN_0051b856`): the chance, then the
/// pitch in [0.865, 1.066], the pan in [-1, 1], and the share of its maximum; a generator
/// with the same seed drawing in that order predicts the cue exactly.
#[test]
fn a_crows_draws_in_order() {
    with_recorder(|out| {
        let mut manager = Ambience::new(77);
        assert!(manager.set_record(11, record(430, 0.2, 1.0, 9)), "the crow");
        let farms = Census { farms: 2, tiles: 100, ..Census::default() };
        assert_eq!(manager.update(&farms, 0.2, 5000, out), 1, "the crow calls");
        let mut expected = Random::new(77);
        assert!(expected.unit() <= 1.0, "the chance draw");
        let pitch = expected.between(0.865, 1.066);
        let pan = expected.between(-1.0, 1.0);
        let volume = expected.unit() * 0.2;
        let cue = out.cues[0];
        assert_eq!(cue.pitch, pitch_value(pitch), "the pitch drawn first");
        assert_eq!(cue.pan, pan_value(pan), "then the pan");
        assert_eq!(cue.volume, volume_of(volume), "then the loudness");
        assert_eq!(manager.update(&farms, 0.2, 13_999, out), 0, "its interval holds it");
    });
}

/// The night bed through an evening: dusk's handler reruns every run (the period is reset
/// after each), so the bed rises with the sun from its start volume, `(2 × sun − 0.9) × 10`
/// of its maximum; night's handler sets it to its maximum (`FUN_0051a96d`); day silences it.
#[test]
fn the_night_bed_rises_through_dusk() {
    with_recorder(|out| {
        let mut manager = Ambience::new(3);
        assert!(manager.set_record(7, record(500, 0.5, 0.0, 0)), "night time");
        let quiet = Census::default();
        manager.update(&quiet, 0.453, 0, out);
        assert_eq!(manager.target(7), 0.05, "the start volume floors the early dusk");
        manager.update(&quiet, 0.47, 100, out);
        let rising = 0.5 * (0.47f32 * 2.0 - 0.9) * 10.0;
        assert!((manager.target(7) - rising).abs() < 1.0e-6, "rising with the sun");
        manager.update(&quiet, 0.6, 200, out);
        assert_eq!(manager.target(7), 0.5, "the whole night bed");
        manager.update(&quiet, 0.3, 300, out);
        assert_eq!(manager.target(7), 0.0, "day silences it");
    });
}

/// A rooster that crows by day waits its whole interval (`FUN_0051a7ea` writes the ninth
/// record's next time, +0x2f0 of the records), so a day entered again within it is silent.
#[test]
fn a_day_rooster_waits_its_interval() {
    with_recorder(|out| {
        let mut manager = Ambience::new(9);
        assert!(manager.set_record(9, record(425, 0.5, 1.0, 60)), "the rooster, always when due");
        let farms = Census { farms: 1, tiles: 100, ..Census::default() };
        assert_eq!(manager.update(&farms, 0.05, 1_000, out), 1, "the morning's crow");
        manager.update(&farms, 0.6, 2_000, out);
        assert_eq!(manager.update(&farms, 0.05, 60_999, out), 0, "a moment short of it");
        manager.update(&farms, 0.6, 61_000, out);
        assert_eq!(manager.update(&farms, 0.05, 61_000, out), 1, "its interval is over");
    });
}

/// The ocean plays over more than a fifth of the view when the trees are few, and the share is
/// the light on the water's corners over the tiles: the same water only remembered weighs half.
#[test]
fn the_ocean_weighs_the_light_on_the_water() {
    with_recorder(|out| {
        let seen = Census { tiles: 100, water_eighths: 8 * 30, ..Census::default() };
        let remembered = Census { water_eighths: 4 * 30, ..seen };
        let mut manager = ambience();
        manager.update(&seen, 0.35, 0, out);
        assert_eq!(manager.target(3), 0.13, "three tenths of it water in sight");
        let mut manager = ambience();
        manager.update(&remembered, 0.35, 0, out);
        assert_eq!(manager.target(3), 0.0, "fifteen hundredths are too little");
    });
}

/// The manager runs only every tenth drawn frame, and only while enabled and not paused; the
/// editor's pause stops every bed, and resuming runs on the very next frame; turning the
/// option off silences the beds.
#[test]
fn runs_every_tenth_frame_while_enabled() {
    with_recorder(|out| {
        let mut manager = ambience();
        let town = Census { citizens: 6, tiles: 100, ..Census::default() };
        for frame in 0..5 {
            manager.frame(&town, 0.35, frame * 16, out);
        }
        assert!(!manager.voiced(1), "disabled: nothing runs");
        manager.set_enabled(true, out);
        manager.resume();
        manager.frame(&town, 0.35, 100, out);
        assert!(manager.voiced(1), "the first frame after resuming runs");
        let started = out.heard.len();
        for frame in 0..9 {
            assert!(manager.waits(), "nothing to count for");
            manager.frame(&town, 0.35, 116 + frame * 16, out);
        }
        assert_eq!(out.heard.len(), started, "nine frames wait");
        assert!(!manager.waits(), "the tenth counts");
        manager.frame(&town, 0.35, 300, out);
        assert!(out.heard.len() > started, "the tenth runs");
        manager.pause(out);
        assert!(!manager.voiced(1) && manager.target(1) == 0.0, "paused: every bed stopped");
        manager.frame(&town, 0.35, 400, out);
        assert!(!manager.voiced(1), "and nothing runs");
        manager.resume();
        manager.frame(&town, 0.35, 500, out);
        assert!(manager.voiced(1), "back at once");
        manager.set_enabled(false, out);
        assert!(!manager.voiced(1), "the option off silences it");
    });
}

/// A bed whose sound does not loop plays once and keeps its voice: it is not started again
/// while its target holds, only set (`ApplyVolume_0051a40b` never restarts a voiced bed).
#[test]
fn a_one_shot_bed_is_not_restarted() {
    with_recorder(|out| {
        let mut manager = Ambience::new(5);
        let once = Record { looping: false, ..record(391, 0.25, 1.0, 0) };
        assert!(manager.set_record(1, once), "a town that does not loop");
        let town = Census { citizens: 10, tiles: 100, ..Census::default() };
        for frame in 0..40 {
            manager.update(&town, 0.35, frame * 1000, out);
            let silent = [0i16; 4410];
            let mut buffer = silent;
            out.mixer.mix(&mut buffer);
        }
        let starts = out.heard.iter().filter(|h| h.0 == '+').count();
        assert_eq!(starts, 1, "started once");
        assert!(!out.cues[0].looping, "as its sound's byte says");
        assert!(manager.voiced(1), "the voice is kept");
    });
}

/// A view of nothing but sea, as at a map's edge: a strip of four tiles has ten corners, all
/// lit. The water's share passes 1, which stopped the game (playtest, 2026-12-21); it is an
/// ocean like any other.
#[test]
fn a_view_of_only_sea_has_more_corners_than_tiles() {
    let census = Census { tiles: 4, water_eighths: 80, ..Census::default() };
    let (water, trees) = census.shares();
    assert!(water > 1.0, "past the share the ocean is heard above");
    assert_eq!(trees, 0.0);
}
