//! Units' sounds: an animation's sound plays when a unit's animation reaches its sound frame
//! (`dbgraphics`: per animation, `sound_0_frame` and `sound_0`, a position in `dbsounds`, whose
//! `sound_path` names the file), by the rules of the two call sites, the animation's step
//! (`EEUnitClass::virtual_47` 0062462b) and its start (`EEComplexUnit::StartAnimation` 005efd6d):
//!
//! - The frame stepped to names one sound: the first slot's when that is its frame, else the
//!   second's. A held animation plays nothing until it starts over.
//! - It plays at the volume, pan and pitch the unit's class gives (slot 11, `GetSoundParameters`:
//!   the record's volume placed where the unit is, `sound::placement`, then the fliers' and
//!   priests' own, `crate::priest_sounds`), looping when its record says so.
//! - A unit keeps one sound (`+0x258`). A looping one named again goes on and is only placed
//!   afresh; another sound, an animation started or a hold stops a looping one, while a one-shot
//!   rings out (`SESoundManager::Stop`'s second argument is whether the sound does not loop
//!   **[likely: read as letting it end]**).
//! - The kept sound follows its unit (`UpdateUnitSoundParameters_00625904`, every third tick, or
//!   every 21st off the screen; here every frame **[port]**).
//!
//! The view watches the units each frame, so a game run faster than a tick a frame can step over
//! a sound frame unheard **[port]**.

use std::collections::BTreeMap;

/// Each of a class's animations (in `game::animation` order): its sound frame, the sound's
/// `dbsounds` position and its record (file, limit and category), if it has one.
type ClassSounds = [[Option<(u16, u16, Entry)>; 2]; game::animation::ANIMATIONS];

use crate::game_sounds::Entry;

/// Units' animation sounds, by graphic (`dbgraphics` position): a unit plays its player's current
/// graphic's (`game::media`), which a tech effect may have replaced.
#[derive(Debug, Default)]
pub struct UnitSounds {
    by_graphic: BTreeMap<i32, ClassSounds>,
}

/// What a unit whose animation has sounds was doing last frame, and the sound it keeps.
#[derive(Clone, Copy, Debug)]
pub struct Last {
    animation: u8,
    frame: u16,
    held: bool,
    kept: Option<Kept>,
    /// Met in the frame being heard: the ones not met by its end are gone.
    met: bool,
}

/// A unit's sound (`EEComplexUnit` `+0x258`): its voice, its `dbsounds` position, its record's
/// volume and whether it loops.
#[derive(Clone, Copy, Debug)]
struct Kept {
    voice: sound::Handle,
    position: u16,
    share: f32,
    looping: bool,
}

/// The units whose animations have sounds, as they were last frame, by id.
pub type Heard = BTreeMap<u32, Last>;

/// One graphic's sounds per animation, as `(sound frame, dbsounds position)`.
fn graphic_sounds(
    row: &db::generated::dbgraphics_graphic::Row<'_>,
) -> [[(i32, i32); 2]; game::animation::ANIMATIONS] {
    let [idle, walk, attack] = motion_sounds(row);
    let [build, carry, chop, mine, forage, hunt, farm] = work_sounds(row);
    // Dying and decaying have no sound fields.
    let none = [(-1, -1); 2];
    let alternate = [
        (row.animation_8_sound_0_frame(), row.animation_8_sound_0()),
        (row.animation_8_sound_1_frame(), row.animation_8_sound_1()),
    ];
    let made =
        [idle, walk, attack, build, carry, chop, mine, forage, hunt, farm, none, none, alternate];
    assert_eq!(made.len(), game::animation::GRAPHIC_INDEX.len(), "one per animation");
    assert!(made[10] == none && made[11] == none, "the end animations are silent");
    made
}

/// An animation's two sound slots, `(frame, dbsounds position)` each.
macro_rules! both {
    ($row:expr, $f0:ident, $s0:ident, $f1:ident, $s1:ident) => {
        [($row.$f0(), $row.$s0()), ($row.$f1(), $row.$s1())]
    };
}

/// The idle (7), walk (13) and attack (0) animations' sounds.
fn motion_sounds(row: &db::generated::dbgraphics_graphic::Row<'_>) -> [[(i32, i32); 2]; 3] {
    let made = [
        both!(
            row,
            animation_7_sound_0_frame,
            animation_7_sound_0,
            animation_7_sound_1_frame,
            animation_7_sound_1
        ),
        both!(
            row,
            animation_13_sound_0_frame,
            animation_13_sound_0,
            animation_13_sound_1_frame,
            animation_13_sound_1
        ),
        both!(
            row,
            animation_0_sound_0_frame,
            animation_0_sound_0,
            animation_0_sound_1_frame,
            animation_0_sound_1
        ),
    ];
    assert_eq!(made.len(), usize::from(game::animation::BUILD), "the motion animations first");
    made
}

/// The work animations' sounds: build (1), carry (2), chop (3), mine (9), forage (10), hunt
/// (11), farm (6).
fn work_sounds(row: &db::generated::dbgraphics_graphic::Row<'_>) -> [[(i32, i32); 2]; 7] {
    let made = [
        both!(
            row,
            animation_1_sound_0_frame,
            animation_1_sound_0,
            animation_1_sound_1_frame,
            animation_1_sound_1
        ),
        both!(
            row,
            animation_2_sound_0_frame,
            animation_2_sound_0,
            animation_2_sound_1_frame,
            animation_2_sound_1
        ),
        both!(
            row,
            animation_3_sound_0_frame,
            animation_3_sound_0,
            animation_3_sound_1_frame,
            animation_3_sound_1
        ),
        both!(
            row,
            animation_9_sound_0_frame,
            animation_9_sound_0,
            animation_9_sound_1_frame,
            animation_9_sound_1
        ),
        both!(
            row,
            animation_10_sound_0_frame,
            animation_10_sound_0,
            animation_10_sound_1_frame,
            animation_10_sound_1
        ),
        both!(
            row,
            animation_11_sound_0_frame,
            animation_11_sound_0,
            animation_11_sound_1_frame,
            animation_11_sound_1
        ),
        both!(
            row,
            animation_6_sound_0_frame,
            animation_6_sound_0,
            animation_6_sound_1_frame,
            animation_6_sound_1
        ),
    ];
    assert_eq!(usize::from(game::animation::BUILD) + made.len(), usize::from(game::animation::DIE));
    made
}

/// The graphics `classes` draw with: each class's own (`dbobjects` `graphic`), and those tech
/// effects install on it (`game::media::installed_graphics`), each once.
fn drawn(
    root: &std::path::Path,
    table: &db::Table<'_>,
    classes: impl Iterator<Item = u16>,
) -> std::collections::BTreeSet<i32> {
    let classes: std::collections::BTreeSet<u16> = classes.collect();
    let own = classes.iter().filter_map(|class| {
        let row = table.record(u32::from(*class)).and_then(db::generated::dbobjects::Row::new)?;
        Some(row.graphic())
    });
    let mut graphics: std::collections::BTreeSet<i32> = own.collect();
    let file = std::fs::read(root.join("game/data/db/dbeffects.dat")).unwrap_or_default();
    let mut effects = vec![game::effects::Effect::default(); game::effects::EFFECT_COUNT_MAX];
    let count = game::effects::load_effects(&file, &mut effects).unwrap_or(0) as usize;
    effects.truncate(count);
    effects.retain(|e| u16::try_from(e.object).is_ok_and(|c| classes.contains(&c)));
    graphics.extend(game::media::installed_graphics(&effects));
    assert!(graphics.len() <= classes.len() + effects.len(), "a graphic per class or effect");
    assert!(effects.len() <= game::effects::EFFECT_COUNT_MAX, "a bounded table");
    graphics
}

impl UnitSounds {
    /// The animation sounds of `classes` (positions in `dbobjects`) from the user's databases
    /// under `root`: their own graphics' and those tech effects install on them (`game::media`).
    pub fn load(
        root: &std::path::Path,
        classes: impl Iterator<Item = u16>,
    ) -> Result<UnitSounds, String> {
        let read = |name: &str| {
            std::fs::read(root.join("game/data/db").join(name)).map_err(|e| format!("{name}: {e}"))
        };
        let (objects, graphics) = (read("dbobjects.dat")?, read("dbgraphics.dat")?);
        // The records by position, as the units' own sounds read them: each with its limit and
        // category, so an animation's sound obeys the manager's rules as any other.
        let records = crate::game_sounds::load_sounds(root);
        if records.is_empty() {
            return Err("dbsounds: no records".to_string());
        }
        let mut per_graphic = Vec::new();
        db::variable::frame("dbgraphics.dat", &graphics, &mut |piece| {
            if piece.kind == "graphic" {
                per_graphic.push(
                    db::generated::dbgraphics_graphic::Row::new(piece.record)
                        .map(|r| graphic_sounds(&r)),
                );
            }
        })
        .map_err(|e| format!("dbgraphics: {e:?}"))?;
        let table = db::Table::parse(&objects, db::generated::dbobjects::RECORD_BYTES)
            .map_err(|e| format!("{e:?}"))?;
        let mut loaded = UnitSounds::default();
        for graphic in drawn(root, &table, classes) {
            let Some(Some(sounds)) = usize::try_from(graphic).ok().and_then(|g| per_graphic.get(g))
            else {
                continue;
            };
            let named: ClassSounds = core::array::from_fn(|a| {
                core::array::from_fn(|slot| {
                    let (frame, sound) = sounds[a][slot];
                    let position = u16::try_from(sound).ok()?;
                    let entry = records.get(usize::from(position))?.as_ref()?;
                    Some((u16::try_from(frame).ok()?, position, entry.clone()))
                })
            });
            loaded.by_graphic.insert(graphic, named);
        }
        assert!(loaded.by_graphic.values().all(|s| s.len() == game::animation::ANIMATIONS));
        assert!(loaded.by_graphic.len() <= 1 << 16, "a graphic each at most");
        assert!(per_graphic.len() < 1 << 16, "a bounded graphics table");
        assert!(records.len() < 1 << 16, "a bounded sounds table");
        let named = loaded.by_graphic.values().flatten().flatten().flatten();
        assert!(named.clone().all(|(_, _, e)| !e.name.is_empty()), "every slot names a file");
        assert!(per_graphic.iter().flatten().all(|s| s.len() == game::animation::ANIMATIONS));
        Ok(loaded)
    }

    /// Every sound file the classes' animations play, by base name.
    pub fn names(&self) -> Vec<String> {
        let slots = self.by_graphic.values().flatten().flatten().flatten();
        let mut names: Vec<String> = slots.map(|(_, _, e)| e.name.clone()).collect();
        names.sort();
        names.dedup();
        assert!(names.windows(2).all(|w| w[0] < w[1]), "each once");
        assert!(names.iter().all(|n| !n.is_empty()), "names are words");
        names
    }

    /// Plays the sounds of the units that have just stepped onto a sound frame, placed as `ear`
    /// hears them, and places the looping ones they keep afresh.
    pub fn update(
        &self,
        world: &game::world::World<'_>,
        ear: &crate::game_sounds::Ear<'_>,
        speaker: &mut crate::speaker::Speaker<'_>,
    ) -> u32 {
        let listener = crate::priest_sounds::listener(ear.camera);
        assert!(listener.iter().all(|v| v.is_finite()), "a point to listen from");
        let mut played = 0u32;
        // The units heard last frame, updated in place: a new map a frame cost an allocation
        // for every unit with sounds.
        let mut last = std::mem::take(&mut speaker.heard);
        assert!(last.values().all(|l| !l.met), "nothing met before the frame");
        for unit in world.living() {
            let graphic = world.kind(unit.owner, unit.class).graphic;
            let sounds = self.by_graphic.get(&graphic);
            let Some(slots) = sounds.and_then(|s| s.get(usize::from(unit.animation))) else {
                continue;
            };
            if slots.iter().all(Option::is_none) {
                continue;
            }
            let before = last.get(&unit.id).copied();
            let now = (unit.animation, unit.frame, unit.animation_held);
            let entered = before.is_none_or(|b| (b.animation, b.frame, b.held) != now);
            let started = before.is_none_or(|b| b.animation != unit.animation);
            let mut kept = before.and_then(|b| b.kept);
            if started || unit.animation_held {
                kept = silence(kept, speaker);
            }
            let parameters = |share: f32| {
                let (volume, pan) = ear.placed_at(world, [unit.x, unit.y, unit.z], share);
                let heard = (ear.player, listener);
                let (volume, pitch) = crate::priest_sounds::adjusted(world, unit, heard, volume);
                (volume, pan, pitch)
            };
            let named = slots.iter().flatten().find(|(frame, _, _)| *frame == unit.frame);
            if let Some((_, position, entry)) = named.filter(|_| entered && !unit.animation_held)
                && kept.is_none_or(|k| !k.looping || k.position != *position)
            {
                silence(kept, speaker);
                let (volume, pan, pitch) = parameters(entry.share);
                let cue = sound::Cue {
                    looping: entry.looping,
                    pitch: sound::placement::pitch_value(pitch),
                    ..entry.cue(*position, (volume, pan))
                };
                let voice = speaker.start(&entry.name, cue);
                played += u32::from(voice.is_some());
                let (share, looping) = (entry.share, entry.looping);
                kept = voice.map(|voice| Kept { voice, position: *position, share, looping });
            }
            let kept = kept.filter(|k| {
                let (volume, pan, pitch) = parameters(k.share);
                speaker.place(k.voice, (volume, pan), pitch)
            });
            let (animation, frame, held) = now;
            last.insert(unit.id, Last { animation, frame, held, kept, met: true });
        }
        // Dead, gone, or playing an animation without sounds: let go in the order of their ids.
        last.retain(|_, heard| {
            if !heard.met {
                silence(heard.kept, speaker);
            }
            core::mem::replace(&mut heard.met, false)
        });
        assert!(last.len() <= world.units().len(), "seen units are units");
        assert!(played as usize <= last.len(), "a sound a unit at most");
        speaker.heard = last;
        played
    }
}

/// Lets go of a unit's sound: a looping one stops, a one-shot rings out.
fn silence(kept: Option<Kept>, speaker: &mut crate::speaker::Speaker<'_>) -> Option<Kept> {
    if let Some(kept) = kept.filter(|k| k.looping) {
        speaker.stop(kept.voice);
        assert!(!speaker.sounding(kept.voice), "stopped");
    }
    assert!(kept.is_none_or(|k| (0.0..=1.0).contains(&k.share)), "a share of full");
    None
}

#[cfg(test)]
mod tests {
    use super::UnitSounds;

    /// Waterloo's classes have animation sounds, and each names a file in the user's sounds.
    #[test]
    fn waterloos_units_have_sounds() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/sounds").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let units = crate::scene::Units::from_path(&root, scenario.to_str().unwrap()).unwrap();
        let sounds = UnitSounds::load(&root, units.by_class.keys().copied()).unwrap();
        let names = sounds.names();
        eprintln!("{} classes, {} sounds", units.by_class.len(), names.len());
        assert!(!names.is_empty(), "units make sounds");
        let missing: Vec<&String> =
            names.iter().filter(|n| !root.join("game/data/sounds").join(n).exists()).collect();
        assert!(missing.len() * 10 <= names.len(), "nearly every sound exists: {missing:?}");
    }
}
