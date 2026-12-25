//! The rain's sounds (`notes/weather.md` 6): its loop, and a rumble of thunder now and then.
//!
//! `EEE3DRain::UpdateSounds` (004ee541) starts the record's first sound (`+0x60`, `dbgfxeffects`
//! 0x90) with the storm, looping as that sound's record says. Every time its wait runs out it
//! draws an integer from 0 to 10, rumbles with the record's third sound (0x98) below 5 and its
//! second (0x94) else, and waits 5 to 14 seconds of game time more; the first wait is 0 to 9
//! seconds (004edb3e). `UpdateSoundParameters` (004ee494) then places both for the storm's middle,
//! the loop at half volume and the rumble at full, and both at 0.4 of that for the storm's first
//! 6.5 seconds. The sounds' own volumes are not used. Snow falls in silence.

use crate::game_sounds::{Ear, Library};

/// The longest first wait, and the shortest later one, in milliseconds (`DAT_0082bc28`).
const WAIT_SPAN: f32 = 9_000.0;
const WAIT_LEAST: f32 = 5_000.0;
/// The loop's share of full volume and the rumble's.
const LOOP_SHARE: f32 = 0.5;
const RUMBLE_SHARE: f32 = 1.0;
/// A young storm's age in milliseconds (`DAT_0082bc14`) and how loud it is (`DAT_0082bc18`).
const YOUNG_MILLISECONDS: f32 = 6_500.0;
const YOUNG_SHARE: f32 = 0.4;
const _: () = assert!(YOUNG_SHARE < 1.0 && WAIT_SPAN > WAIT_LEAST);

/// A storm as it is heard: which one, where its middle is, how old it is, and its record's
/// three sounds (the loop's and the rumbles').
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub storm: u32,
    pub at: (f32, f32),
    pub age: f32,
    pub sounds: [Option<u16>; 3],
}

/// One storm's voices: its age when last heard, the milliseconds to its next rumble, its loop
/// and its latest rumble.
#[derive(Debug)]
struct Voice {
    storm: u32,
    age: f32,
    wait: f32,
    rain: Option<sound::Handle>,
    rumble: Option<sound::Handle>,
}

/// The voices of the storms now raining.
#[derive(Debug, Default)]
pub struct Voices(Vec<Voice>);

/// How loud a storm of `age` milliseconds plays a sound of `share`.
fn share_at(age: f32, share: f32) -> f32 {
    assert!(age >= 0.0, "an age");
    let heard = if age < YOUNG_MILLISECONDS { share * YOUNG_SHARE } else { share };
    assert!((0.0..=1.0).contains(&heard), "a share of full");
    heard
}

impl Voice {
    /// Counts the wait down by `elapsed` milliseconds; the sound to rumble with when it is over.
    fn rumbles(
        &mut self,
        (elapsed, sounds): (f32, &[Option<u16>; 3]),
        random: &mut sound::random::Random,
    ) -> Option<u16> {
        assert!(elapsed >= 0.0, "time runs forward");
        self.wait -= elapsed;
        if self.wait > 0.0 {
            return None;
        }
        let which = if random.whole_between(0, 10) < 5 { 2 } else { 1 };
        self.wait = (random.unit() * WAIT_SPAN).floor() + WAIT_LEAST;
        assert!((WAIT_LEAST..=WAIT_LEAST + WAIT_SPAN).contains(&self.wait), "5 to 14 seconds");
        sounds[which]
    }
}

impl Voices {
    /// One frame of `storms` raining in `world`: the new ones' loops start, the due ones rumble,
    /// every voice is placed for `ear`, and a storm over takes its loop and its rumble with it
    /// (`EEE3DRain`'s destructor 004ed8ea, through 004eefea and 004ef00f). Returns the
    /// sounds started.
    pub fn update(
        &mut self,
        (library, world): (&Library, &game::world::World<'_>),
        (ear, storms): (&Ear<'_>, &[Heard]),
        speaker: &mut crate::speaker::Speaker<'_>,
        random: &mut sound::random::Random,
    ) -> u32 {
        self.0.retain(|voice| {
            let raining = storms.iter().any(|s| s.storm == voice.storm);
            if !raining {
                [voice.rain, voice.rumble].into_iter().flatten().for_each(|v| speaker.stop(v));
            }
            raining
        });
        let mut played = 0;
        for heard in storms {
            let mut start = |sound: Option<u16>, share: f32, looping: bool| {
                let entry = sound.and_then(|s| library.entry(s))?;
                let placed = ear.placed(world, heard.at, share_at(heard.age, share));
                let cue = entry.cue(sound?, placed);
                let cue = sound::Cue { looping: looping && entry.looping, ..cue };
                let handle = speaker.start(&entry.name, cue);
                played += u32::from(handle.is_some());
                handle
            };
            let at = self.0.iter().position(|v| v.storm == heard.storm).unwrap_or_else(|| {
                let rain = start(heard.sounds[0], LOOP_SHARE, true);
                let wait = random.unit() * WAIT_SPAN;
                let (storm, age) = (heard.storm, heard.age);
                self.0.push(Voice { storm, age, wait, rain, rumble: None });
                self.0.len() - 1
            });
            let voice = &mut self.0[at];
            let elapsed = (heard.age - voice.age).max(0.0);
            voice.age = heard.age;
            if let Some(rumble) = voice.rumbles((elapsed, &heard.sounds), random) {
                voice.rumble = start(Some(rumble), RUMBLE_SHARE, false);
            }
            for (kept, share) in [(&mut voice.rain, LOOP_SHARE), (&mut voice.rumble, RUMBLE_SHARE)]
            {
                let placed = ear.placed(world, heard.at, share_at(heard.age, share));
                *kept = kept.filter(|handle| speaker.set(*handle, placed.0));
            }
        }
        assert_eq!(self.0.len(), storms.len(), "a voice a storm");
        assert!(played as usize <= storms.len() * 2, "a loop and a rumble at most");
        played
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A storm is heard at 0.4 of its sounds' shares until it is 6.5 seconds old.
    #[test]
    fn a_young_storm_is_quiet() {
        assert!((share_at(0.0, LOOP_SHARE) - 0.2).abs() < 1.0e-6);
        assert!((share_at(6_499.0, RUMBLE_SHARE) - 0.4).abs() < 1.0e-6);
        assert!((share_at(6_500.0, LOOP_SHARE) - 0.5).abs() < 1.0e-6);
    }

    /// Over ten minutes the rumbles come 5 to 14 seconds apart, some with each of the two
    /// sounds, and never with the loop's.
    #[test]
    fn thunder_rumbles_every_few_seconds() {
        let mut random = sound::random::Random::new(7);
        let mut voice = Voice { storm: 1, age: 0.0, wait: 0.0, rain: None, rumble: None };
        let sounds = [Some(10), Some(11), Some(12)];
        let (mut last, mut heard) = (None::<u32>, [0u32; 3]);
        for tick in 0..12_000u32 {
            let Some(sound) = voice.rumbles((50.0, &sounds), &mut random) else { continue };
            heard[usize::from(sound - 10)] += 1;
            if let Some(last) = last {
                let apart = (tick - last) * 50;
                assert!((5_000..=14_050).contains(&apart), "{apart} ms apart");
            }
            last = Some(tick);
        }
        assert_eq!(heard[0], 0, "the loop's is not thunder");
        assert!(heard[1] > 10 && heard[2] > 10, "{heard:?}");
    }

    /// The user's rain record names a loop, "3DRain" by its record's looping byte, and two
    /// rumbles that do not loop; the snow's names none that the port would play.
    #[test]
    fn the_users_rain_has_its_sounds() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let library = Library::load(&root, core::iter::empty());
        let effects = crate::effects::Library::load(&root);
        let rains: Vec<_> = effects
            .kinds
            .iter()
            .filter_map(|k| match k {
                view::effects::Kind::Weather(kind) => Some(kind),
                _ => None,
            })
            .collect();
        assert!(rains.iter().any(|k| !k.snow), "a rain record");
        for kind in rains.iter().filter(|k| !k.snow) {
            let [rain, second, third] = kind.sounds.map(|s| s.and_then(|s| library.entry(s)));
            assert!(rain.is_some_and(|e| e.looping), "the loop: {rain:?}");
            assert!(second.is_some_and(|e| !e.looping), "a rumble: {second:?}");
            assert!(third.is_some_and(|e| !e.looping), "a rumble: {third:?}");
        }
        assert!(rains.iter().filter(|k| k.snow).all(|k| k.sounds == [None; 3]), "silent snow");
    }
}
