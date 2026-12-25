//! Effects' sounds (`UpdateUnitLoopingSound_0053bfa4`, `notes/sound.md` 5.2): an effect drawn
//! with a graphic's animation plays that graphic's animation 0 sounds, each as the effect steps
//! onto its frame, at the effect's place and the sound record's volume, looping when the record
//! says so. The effect keeps the sound: each frame it is placed afresh, and the effect's end
//! stops it when it loops, while a one-shot rings out.
//!
//! Of the effects that call it, the retail records with sounds are the emitters
//! (`EEE3DParticleEmitter::Update` 004ec812: a burning building's fires and an exploding
//! aircraft) and the vermin of the plague (`EEE3DDisease::Update` 004e3c55). An emitter has no
//! frames: it plays the sound of frame 0 on its first update and never again, even if no
//! channel was free. The vermin try again each time their animation comes round to the frame.

use crate::game_sounds::Entry;
use std::collections::BTreeMap;

/// A graphic's two sound slots: each its frame, the sound's `dbsounds` position and its record.
type Slots = [Option<(u32, u16, Entry)>; 2];

/// The effects' sounds, by `dbgfxeffects` record.
#[derive(Debug, Default)]
pub struct EffectSounds {
    by_record: BTreeMap<u16, Slots>,
}

/// An effect that may sound this frame: its record, what tells it from others of its record
/// (none for a free-standing one, which starts its sound and lets it ring), its place, its
/// frame, and whether it is an emitter, which plays only as it begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Source {
    pub record: u16,
    pub key: Option<u64>,
    pub at: [f32; 2],
    pub frame: u32,
    pub emitter: bool,
}

/// What a sounding effect was doing last frame: its frame, and the sound it keeps, with its
/// position, its record's volume and whether it loops.
#[derive(Clone, Copy, Debug)]
pub struct Kept {
    frame: u32,
    voice: Option<(sound::Handle, u16, f32, bool)>,
}

/// The effects with sounds, as they were last frame, by record and key.
pub type Heard = BTreeMap<(u16, u64), Kept>;

impl EffectSounds {
    /// The sounds of every emitter and vermin record, from the user's databases under `root`;
    /// none without them. `sounds` is the sound table by position.
    pub fn load(root: &std::path::Path, sounds: &[Option<Entry>]) -> EffectSounds {
        use db::generated::{dbgfxeffects, dbgraphics_graphic};
        let read = |name: &str| std::fs::read(root.join("game/data/db").join(name));
        let (effects, graphics) = (
            read("dbgfxeffects.dat").unwrap_or_default(),
            read("dbgraphics.dat").unwrap_or_default(),
        );
        let mut slots: Vec<Slots> = Vec::new();
        let slot = |frame: i32, position: i32| {
            let position = u16::try_from(position).ok()?;
            let entry = sounds.get(usize::from(position))?.as_ref()?;
            Some((u32::try_from(frame).ok()?, position, entry.clone()))
        };
        let framed = db::variable::frame("dbgraphics.dat", &graphics, &mut |piece| {
            if piece.kind == "graphic" {
                let row = dbgraphics_graphic::Row::new(piece.record);
                slots.push(row.map_or([None, None], |r| {
                    [
                        slot(r.animation_0_sound_0_frame(), r.animation_0_sound_0()),
                        slot(r.animation_0_sound_1_frame(), r.animation_0_sound_1()),
                    ]
                }));
            }
        });
        let table = db::Table::parse(&effects, dbgfxeffects::RECORD_BYTES).ok();
        let (Ok(_), Some(table)) = (framed, table) else { return EffectSounds::default() };
        let mut made = EffectSounds::default();
        for record in 0..u16::try_from(table.count()).unwrap_or(u16::MAX) {
            let row = table.record(u32::from(record)).and_then(dbgfxeffects::Row::new);
            let Some(row) = row.filter(|r| matches!(r.effect_type(), EMITTER | DISEASE)) else {
                continue;
            };
            let found = usize::try_from(row.graphic()).ok().and_then(|g| slots.get(g));
            if let Some(found) = found.filter(|s| s.iter().any(Option::is_some)) {
                made.by_record.insert(record, found.clone());
            }
        }
        assert!(made.by_record.len() <= table.count() as usize, "a record each at most");
        assert!(made.by_record.values().all(|s| s.iter().any(Option::is_some)), "with sounds");
        made
    }

    /// Every sound file the effects play, by base name.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        let entries = self.by_record.values().flatten().flatten().map(|(_, _, e)| e);
        assert!(entries.clone().all(|e| !e.name.is_empty()), "names are words");
        assert!(entries.clone().count() <= self.by_record.len() * 2, "two a record at most");
        entries.map(|e| e.name.as_str())
    }

    /// Plays the sounds of the `sources` that have just stepped onto a sound frame, places the
    /// kept ones afresh and stops the looping ones whose effects ended. Returns how many began.
    pub fn update(
        &self,
        sources: &[Source],
        (world, ear): (&game::world::World<'_>, &crate::game_sounds::Ear<'_>),
        speaker: &mut crate::speaker::Speaker<'_>,
    ) -> u32 {
        let mut last = std::mem::take(&mut speaker.effects_heard);
        let (mut seen, mut played) = (Heard::new(), 0u32);
        for source in sources {
            let Some(slots) = self.by_record.get(&source.record) else { continue };
            let before = source.key.and_then(|key| last.remove(&(source.record, key)));
            let entered = before.is_none_or(|b| !source.emitter && b.frame != source.frame);
            let mut voice = before.and_then(|b| b.voice);
            let named = slots.iter().flatten().find(|(frame, _, _)| *frame == source.frame);
            let goes_on = |position| voice.is_some_and(|v| v.3 && v.1 == position);
            if let Some((_, position, entry)) = named.filter(|n| entered && !goes_on(n.1)) {
                silence(voice, speaker);
                let placed = ear.placed(world, source.at.into(), entry.share);
                let cue = sound::Cue { looping: entry.looping, ..entry.cue(*position, placed) };
                let started = speaker.start(&entry.name, cue);
                played += u32::from(started.is_some());
                voice = started.map(|v| (v, *position, entry.share, entry.looping));
            }
            let Some(key) = source.key else {
                // Nothing tells it from the next of its record, so it cannot be followed
                // **[port]**: a looping one would never stop, and no retail record has one.
                silence(voice, speaker);
                continue;
            };
            voice = voice.filter(|(handle, _, share, _)| {
                speaker.place(*handle, ear.placed(world, source.at.into(), *share), 1.0)
            });
            seen.insert((source.record, key), Kept { frame: source.frame, voice });
        }
        for gone in last.into_values() {
            silence(gone.voice, speaker);
        }
        assert!(seen.len() <= sources.len(), "an effect each at most");
        assert!(played as usize <= sources.len(), "a sound an effect at most");
        speaker.effects_heard = seen;
        played
    }
}

/// The effect types (`dbgfxeffects` `effect_type`) whose sounds play: `EEE3DParticleEmitter` and
/// `EEE3DDisease`.
const EMITTER: i32 = 58;
const DISEASE: i32 = 35;

/// Lets go of an effect's sound: a looping one stops, a one-shot rings out.
fn silence(
    voice: Option<(sound::Handle, u16, f32, bool)>,
    speaker: &mut crate::speaker::Speaker<'_>,
) {
    assert!(voice.is_none_or(|v| (0.0..=1.0).contains(&v.2)), "a share of full");
    if let Some((handle, ..)) = voice.filter(|v| v.3) {
        speaker.stop(handle);
        assert!(!speaker.sounding(handle), "stopped");
    }
}

#[cfg(test)]
mod tests {
    use super::{EffectSounds, Source};

    /// The user's records: the fire emitter loops its fire, the aircraft's explosion plays once
    /// and the vermin loop their rats; then a fire heard on a world starts one voice, goes on
    /// without another, and falls silent when the fire goes out.
    #[test]
    fn the_users_fires_rats_and_explosions_sound() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/sounds").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let sounds = EffectSounds::load(&root, &crate::game_sounds::load_sounds(&root));
        let first = |record: u16| {
            let slot = sounds.by_record.get(&record).and_then(|s| s[0].as_ref());
            slot.map(|(frame, _, e)| (*frame, e.name.clone(), e.looping))
        };
        let named = |name: &str, looping| Some((0, name.to_owned(), looping));
        assert_eq!(first(174), named("fire-8.wav", true));
        assert_eq!(first(208), named("explosion1-8.wav", false));
        for vermin in [39, 43, 44] {
            assert_eq!(first(vermin), named("rats-8.wav", true));
        }
        let bank = crate::speaker::bank(&root, sounds.names());
        assert_eq!(bank.len(), 3, "each file once, all in the install");
        let path = scenario.to_str().unwrap();
        let mut sim = crate::sim::Sim::from_path(&root, path).unwrap();
        let world = sim.world().unwrap();
        #[allow(clippy::cast_precision_loss, reason = "a map side")]
        let camera = crate::sim::camera_over(Some(&world), 1, world.map().side() as f32);
        let ear = crate::game_sounds::Ear::new(1, &camera, (640, 480));
        let mut speaker = crate::speaker::Speaker::new(&bank, true);
        let unit = world.units().iter().find(|u| u.owner == 1 && u.alive).unwrap();
        let at = [unit.x, unit.y];
        let fire = Source { record: 174, key: Some(1), at, frame: 0, emitter: true };
        assert_eq!(sounds.update(&[fire], (&world, &ear), &mut speaker), 1, "it begins");
        assert_eq!(sounds.update(&[fire], (&world, &ear), &mut speaker), 0, "and goes on");
        assert_eq!(speaker.effects_heard.len(), 1);
        assert_eq!(sounds.update(&[], (&world, &ear), &mut speaker), 0);
        assert!(speaker.effects_heard.is_empty(), "the fire is out");
    }
}
