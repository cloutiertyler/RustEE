//! A class's media for each player: its graphic, with the animations that come with it, its
//! button and its six sounds, which tech effects replace per player (`notes/economy.md` 5.5).
//!
//! The per-player class stats (`EEUnitClassUpgrade`, the port's `World::kind`) start them from
//! the class (`InitializeFromClass` 00627942): the graphic (`stats+0x68`), the button
//! (`+0x64`), and the sounds made (`+0x6c`), the acknowledgements (`+0x74`), the selections
//! (`+0x7c`) and death (`+0x70`). Three effect kinds replace them, each through the player
//! (`EEPlayer::ReplaceClassGraphic_00555b0d`, `InstallClassCommand_00555b31` and the four
//! `ReplaceClassSound`s), which forwards to the stats of a class below 0x300:
//!
//! - **Kind 6** (`TechEffectReplaceGraphic` 005ba3d6): the object's graphic. Its living units
//!   and bodies keep their place in what they play (`FUN_005f1463`): the frame's share of the
//!   old animation, as an `f32`, times the new one's frame count, rounded to nearest, from the
//!   new start, at most its end; turret angles are kept by index. Only while the class holds a
//!   media reference (`stats+0x154`, 005ba3d6), which a unit of play has given it but a loading
//!   one not yet: the epochs a load starts its players with leave the file's frames as they are.
//! - **Kinds 15 to 18, 20 and 21** (`TechEffectReplaceSound` 005ba4a8): one of its sounds.
//! - **Kind 1** (`TechEffectInstallCommand` 005ba2b8): the button of the tech `tech_id` names,
//!   on that tech's node and on the class its tech makes.
//!
//! Kinds 6 and the sounds apply only when no later effect of the same kind on the same class
//! lies in an epoch below the player's start (`EETechTree::IsLatestEffect_005bc011`), so a late
//! start replays only the last of them. The graphic decides the animations, which the
//! simulation plays, so it is saved and checksummed; the button and sounds are saved with it.
//! What the original does besides, loading and releasing the media (`SetGraphic_00627fed` and
//! its siblings, `FUN_00555a56`) and refreshing the panel, is presentation.

use crate::effects::Effect;
use crate::world::World;

/// Effect kind 1: install a button on a tech's node and its class.
pub(crate) const EFFECT_INSTALL_BUTTON: i32 = 1;
/// Effect kind 6: replace the object's graphic.
pub(crate) const EFFECT_REPLACE_GRAPHIC: i32 = 6;
/// The kinds that set the player's interface graphic (`FUN_005ba383`).
pub(crate) const EFFECTS_SET_INTERFACE: core::ops::RangeInclusive<i32> = 12..=14;
/// Classes the player's forwarders reach (`param_2 < 0x300`).
const CLASS_LIMIT: u16 = 0x300;
/// The epochs' node lists hold ids above this (`EETechTreeEpoch::CollectTechIds_005bd94c`).
const NODE_ID_MIN: i32 = 14;

/// The sound slot (`Class::sounds`, `dbobjects` order) a sound effect kind replaces, read from
/// `TechEffectReplaceSound` and `InitializeFromClass`: 16 made (`+0x6c`, `sound_0`), 15 and 20
/// the acknowledgements (`+0x74`, `sound_1` and `sound_2`), 18 and 21 the selections (`+0x7c`,
/// `sound_3` and `sound_4`), 17 death (`+0x70`, `sound_5`).
pub(crate) fn sound_slot(kind: i32) -> Option<usize> {
    let slot = match kind {
        16 => Some(0),
        15 => Some(1),
        20 => Some(2),
        18 => Some(3),
        21 => Some(4),
        17 => Some(5),
        _ => None,
    };
    assert!(slot.is_none_or(|s| s < crate::classes::SOUND_SLOTS), "a slot of six");
    assert!(slot.is_none() || (15..=21).contains(&kind) && kind != 19, "a sound kind");
    slot
}

/// Where a tech lies in the media lists (`EETechTree` setup, 005bb475): epoch by epoch, each
/// epoch's techs (ids above 14, its id range) in id order, then the epoch itself.
fn list_key(id: i32) -> (i32, bool, i32) {
    let epoch = if (0..NODE_ID_MIN).contains(&id) { id } else { id / 1000 - 1 };
    let key = (epoch, (0..NODE_ID_MIN).contains(&id), id);
    assert!(key.1 || !(0..=NODE_ID_MIN).contains(&id), "an epoch, or a node above 14");
    assert!(!key.1 || key.0 == id, "an epoch lists itself last");
    key
}

/// The graphics kind 6 effects install, as the edge needs them besides the classes' own: for
/// the turret table (`crate::turrets`) and the models it loads.
pub fn installed_graphics(effects: &[Effect]) -> impl Iterator<Item = i32> + '_ {
    assert!(effects.len() <= crate::effects::EFFECT_COUNT_MAX, "a bounded table");
    let installed = effects.iter().filter(|e| e.kind == EFFECT_REPLACE_GRAPHIC && e.graphic > 0);
    installed.map(|e| e.graphic)
}

/// The sounds the sound effects install, as the edge needs them to load their files.
pub fn installed_sounds(effects: &[Effect]) -> impl Iterator<Item = i32> + '_ {
    assert!(effects.len() <= crate::effects::EFFECT_COUNT_MAX, "a bounded table");
    let installed = effects.iter().filter(|e| sound_slot(e.kind).is_some() && e.sound >= 0);
    installed.map(|e| e.sound)
}

impl World<'_> {
    /// Whether `class` (a `dbobjects` position) is one the player's forwarders reach: present,
    /// and below 0x300.
    fn media_class(&self, object: i32) -> Option<u16> {
        let class = u16::try_from(object).ok().filter(|c| *c < CLASS_LIMIT)?;
        let present = self.rules.classes.get(usize::from(class)).is_some_and(|c| c.present);
        assert!(!present || usize::from(class) < self.rules.classes.len(), "a class of the rules");
        assert!(class < CLASS_LIMIT, "below the forwarders' limit");
        present.then_some(class)
    }

    /// `EETechTree::IsLatestEffect_005bc011`: false when a tech after `tech` (a position in the
    /// techs) in the list of kind `kind` effects on `class` lies in an epoch below `owner`'s
    /// start and is not disabled for it. The list holds each tech whose research event has such
    /// an effect, in [`list_key`] order. A start of 0 has no epoch below it.
    fn latest_effect(&self, owner: u8, tech: u16, class: u16, kind: i32) -> bool {
        let start = self.starting_epoch(owner);
        if start == 0 {
            return true;
        }
        let own = list_key(self.rules.techs[usize::from(tech)].id);
        let catalog = self.rules.catalog;
        let names = |t: &crate::techs::Tech| {
            catalog.event(t.research_event).any(|e| e.kind == kind && e.object == i32::from(class))
        };
        let later = self.rules.techs.iter().filter(|t| t.id > NODE_ID_MIN || t.is_epoch());
        let blocked = later
            .filter(|t| list_key(t.id) > own && t.epoch < start)
            .any(|t| names(t) && !self.tech_disabled(owner, t.id));
        assert!(start < crate::techs::EPOCH_COUNT, "an epoch");
        assert!(usize::from(tech) < self.rules.techs.len(), "a tech of the rules");
        !blocked
    }

    /// Applies a media effect of tech `tech` (a position in the techs) for `owner`: kind 1, 6
    /// or a sound kind. False for any other kind.
    pub(crate) fn apply_media(&mut self, owner: u8, tech: u16, effect: &Effect) -> bool {
        assert!(self.player(owner).is_some(), "effects run for players in the game");
        if effect.kind == EFFECT_INSTALL_BUTTON {
            self.install_button(owner, effect);
            return true;
        }
        if EFFECTS_SET_INTERFACE.contains(&effect.kind) {
            // `TechEffectSetTreeGraphic_005ba383` stores the effect's graphic as it is, with no
            // test of the epoch's latest effect, and posts the interface refresh.
            self.player_state_mut(owner).interface_graphic = effect.graphic;
            return true;
        }
        let graphic = effect.kind == EFFECT_REPLACE_GRAPHIC;
        let slot = sound_slot(effect.kind);
        if !graphic && slot.is_none() {
            return false;
        }
        let Some(class) = self.media_class(effect.object) else { return true };
        if !self.latest_effect(owner, tech, class, effect.kind) {
            return true;
        }
        match slot {
            // `FUN_00405a58` finds a sound at every position of `dbsounds`: its loader
            // (004d4840) makes one for each record, and no effect names one past the end
            // (`cargo db check` proves the references).
            Some(slot) if effect.sound >= 0 => {
                self.stats_mut(owner, class).sounds[slot] = effect.sound
            }
            Some(_) => {}
            None => self.replace_graphic(owner, class, effect.graphic),
        }
        assert!(graphic || slot.is_some(), "a media kind");
        true
    }

    /// Kind 1 (`TechEffectInstallCommand` 005ba2b8): when the tech `tech_id` names exists and
    /// the button is one (`GetButtonRecord_005bb037`), the button goes on the tech's node and
    /// on the class its tech makes, for `owner`. The node's button is the class's while the
    /// tech makes one ([`World::tech_button`]).
    fn install_button(&mut self, owner: u8, effect: &Effect) {
        let Ok(at) = self.rules.techs.binary_search_by_key(&effect.tech_id, |t| t.id) else {
            return;
        };
        if effect.button < 0 {
            return;
        }
        let Some(class) = self.media_class(self.rules.techs[at].object) else { return };
        self.stats_mut(owner, class).button = effect.button;
        assert_eq!(self.kind(owner, class).button, effect.button, "installed");
        assert!(effect.button >= 0, "a button");
    }

    /// The button `player`'s panel shows for `tech`: the one installed on its class by kind 1
    /// once one is, else the tech's own (`EETechTreeNode::SetButton` 005bf53b sets the node's
    /// with the class's) **[likely: the node's own button is kept only through its class]**.
    pub fn tech_button(&self, player: u8, tech: &crate::techs::Tech) -> i32 {
        let Some(class) = self.media_class(tech.object) else { return tech.button };
        let (installed, base) =
            (self.kind(player, class).button, self.rules.classes[usize::from(class)].button);
        let shown = if installed == base { tech.button } else { installed };
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        assert!(shown == tech.button || shown == installed, "the tech's or the class's");
        shown
    }

    /// Kind 6 for `owner`'s `class`: when `graphic` is one of the catalog's (`FUN_00406a4f`; 0
    /// is the empty record), the stats take it and its animations, and every unit of the class
    /// in the player's list, bodies included, keeps its place in what it plays.
    fn replace_graphic(&mut self, owner: u8, class: u16, graphic: i32) {
        let graphics = self.rules.catalog.graphics;
        let Some(animations) =
            usize::try_from(graphic).ok().filter(|g| *g > 0).and_then(|g| graphics.get(g))
        else {
            return;
        };
        let old = *self.kind(owner, class);
        let stats = self.stats_mut(owner, class);
        (stats.graphic, stats.animations) = (graphic, *animations);
        let kept = if self.recording.loading { 0 } else { self.unit_count };
        for index in 0..kept {
            let unit = &self.units[crate::map::index(index)];
            if !unit.deleted && unit.owner == owner && unit.class == class {
                // One made in this tick is not yet on that list: it keeps its frame, and the
                // model it stands in.
                if self.waits_to_be_added(index) {
                    let unit = &mut self.units[crate::map::index(index)];
                    let shown = !crate::sight::waiting_to_begin(unit);
                    if shown && unit.made_graphic == 0 {
                        unit.made_graphic = old.graphic.max(0);
                    }
                    continue;
                }
                self.units[crate::map::index(index)].made_graphic = 0;
                self.keep_place(index, &old);
            }
        }
        // The walk is over the player's list, which a projectile joins as its tick ends
        // (005ba3d6): one made earlier in this tick keeps the model `StartAnimation` gave it
        // (005efd6d) while it flies, the others take the new one (005e7c72).
        for shot in &mut self.shots[..self.shot_count] {
            if shot.source.owner == owner && shot.projectile == class {
                let waits = shot.activation == crate::active::WAITING;
                shot.made_graphic = match (waits, shot.made_graphic) {
                    (false, _) => 0,
                    (true, 0) => old.graphic.max(0),
                    (true, kept) => kept,
                };
            }
        }
        // A class holding a media reference releases its old graphic and loads the new one at
        // once (`EEUnitClass::SetGraphic_00627fed`, `crate::media_references`).
        self.regraph_referenced(owner, class, old.graphic, graphic);
        assert_eq!(self.kind(owner, class).graphic, graphic, "the graphic installed");
        assert_eq!(self.kind(owner, class).animations, *animations, "with its animations");
    }

    /// `FUN_005f1463` for unit `index`, whose class's stats were `old` before the new graphic:
    /// the frame's share of its animation, clamped to 0..1, carried to the new one, and the
    /// turret angles past the old graphic's turrets cleared. The next frame and the attached
    /// effects it also rebuilds are presentation.
    fn keep_place(&mut self, index: u32, old: &crate::classes::Class) {
        let unit = self.units[crate::map::index(index)];
        let place = usize::from(unit.animation);
        let (before, after) = (old.animations[place], self.class_of(&unit).animations[place]);
        let count = |a: &crate::animation::Animation| {
            u32::from(a.end).wrapping_sub(u32::from(a.start)).wrapping_add(1)
        };
        // `(float)(uint)(frame - start) / (float)count`, kept on the x87's stack (005f14a2);
        // its product with the new count is stored as an `f32` before `fistp` (005f14df).
        let offset = u32::from(unit.frame).wrapping_sub(u32::from(before.start));
        #[allow(clippy::cast_precision_loss, reason = "fild of the original's integers")]
        #[allow(clippy::cast_possible_wrap, reason = "the count is read as a signed int")]
        let share = crate::scalar::X87::load_double(f64::from(offset))
            / crate::scalar::X87::load_double(f64::from(count(&before) as i32));
        let whole = crate::scalar::X87::load(1.0);
        let none = crate::scalar::X87::load(0.0);
        let share = if share >= 0.0 { if share > 1.0 { whole } else { share } } else { none };
        let scaled = (crate::scalar::X87::load_double(f64::from(count(&after))) * share).store();
        let scaled = crate::scalar::X87::load(scaled);
        let frame = u32::try_from(scaled.round()).unwrap_or(0).wrapping_add(u32::from(after.start));
        let frame = frame.min(u32::from(after.end));
        let turrets = self.turrets.map_or(0, |t| t.of(old.graphic).len());
        let unit = &mut self.units[crate::map::index(index)];
        unit.frame = u16::try_from(frame).unwrap_or(after.end);
        unit.turret_angles.iter_mut().skip(turrets).for_each(|a| *a = 0.0);
        assert!(unit.frame <= after.end.max(after.start), "inside the new animation");
        assert!((0.0..=1.0).contains(&share.double()), "a share of the animation");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::animation::{Animation, Animations, IDLE};
    use crate::effects::{Effect, Event};
    use crate::world::tests::Fixture;

    /// A looping animation over frames `start..=end`.
    fn frames(start: u16, end: u16) -> Animation {
        Animation { start, end, frame_milliseconds: 100, looping: true, ..Animation::default() }
    }

    /// Graphics 1 (idle on frames 10 to 19) and 2 (idle on 100 to 104); the citizen (class 2)
    /// draws with 1. Each `(id, epoch, effects)` becomes a tech whose event runs those effects.
    fn media_fixture(techs: &[(i32, u8, &[Effect])]) -> Fixture {
        let mut fixture = Fixture::new();
        let graphic = |idle: Animation| -> Animations {
            let mut animations = [Animation::default(); crate::animation::ANIMATIONS];
            animations[usize::from(IDLE)] = idle;
            animations
        };
        fixture.graphics =
            std::vec![graphic(frames(0, 0)), graphic(frames(10, 19)), graphic(frames(100, 104))];
        fixture.classes[2].graphic = 1;
        fixture.classes[2].animations = fixture.graphics[1];
        fixture.classes[2].button = 5;
        fixture.classes[2].sounds = [1, 2, 3, 4, 5, 6];
        for (id, epoch, effects) in techs {
            let first = u16::try_from(fixture.event_effects.len()).unwrap();
            for effect in *effects {
                fixture.event_effects.push(u16::try_from(fixture.effects.len()).unwrap());
                fixture.effects.push(*effect);
            }
            let count = u16::try_from(effects.len()).unwrap();
            fixture.events.push(Event { first, count });
            let event = i32::try_from(fixture.events.len() - 1).unwrap();
            let at = fixture.techs.partition_point(|t| t.id < *id);
            let tech = crate::techs::Tech {
                id: *id,
                epoch: *epoch,
                research_event: event,
                ..Default::default()
            };
            fixture.techs.insert(at, tech);
        }
        fixture
    }

    fn graphic(object: i32, graphic: i32) -> Effect {
        Effect { kind: super::EFFECT_REPLACE_GRAPHIC, object, graphic, ..Effect::default() }
    }

    /// A class is given another graphic in the tick one of its projectiles is made: that one,
    /// not on its player's list before the tick ends, keeps the model it was made with, through
    /// a save too, and the one already flying takes the new (005ba3d6). The next change finds
    /// both listed. (A woman's spear thrown in the tick of an epoch, rich 3004, tick 3,721.)
    #[test]
    fn a_projectile_made_in_the_tick_keeps_its_model() {
        let techs: [(i32, u8, &[Effect]); 2] =
            [(9300, 0, &[graphic(2, 2)]), (9400, 0, &[graphic(2, 1)])];
        let (mut first, mut second) = (media_fixture(&techs), media_fixture(&techs));
        let mut world = first.world(3);
        let source = crate::shots::Source { owner: 1, class: 2, ..Default::default() };
        let waiting = crate::active::WAITING;
        let listed = world.next_activation();
        for (at, activation) in [(0, listed), (1, waiting)] {
            let own =
                crate::shots::Shot { source, projectile: 2, activation, ..Default::default() };
            world.shots[at] = own;
        }
        world.shot_count = 2;
        assert!(world.grant(1, 9300));
        let made = |world: &crate::world::World<'_>| [0, 1].map(|at| world.shots[at].made_graphic);
        assert_eq!(made(&world), [0, 1], "only the one not listed keeps the old");
        world.shots[1].activation = world.next_activation();
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(made(&loaded), [0, 1], "kept by a save");
        assert!(world.grant(1, 9400));
        assert_eq!(made(&world), [0, 0], "listed, it takes the next");
    }

    /// Two citizens, one made in the tick their class is given another graphic: that one, not on
    /// its player's list before the tick ends, keeps its frame and the model it stands in
    /// (005ba3d6), through a save too, until its animation starts (005efd6d) or steps a frame.
    #[test]
    fn a_unit_made_in_the_tick_keeps_its_model_until_it_moves_a_frame() {
        let techs: [(i32, u8, &[Effect]); 1] = [(9300, 0, &[graphic(2, 2)])];
        let (mut first, mut second) = (media_fixture(&techs), media_fixture(&techs));
        let mut world = first.world(3);
        let older = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
        world.added.ticking = true;
        let made = world.spawn(1, 2, 5.5, 5.5, None).unwrap();
        for id in [older, made] {
            let index = world.index_of(id).unwrap();
            let unit = world.unit_mut(index);
            (unit.animation, unit.frame, unit.animation_held) = (IDLE, 15, true);
        }
        assert!(world.grant(1, 9300));
        let has = |world: &crate::world::World<'_>, id| {
            let unit = world.unit(id).unwrap();
            (unit.made_graphic, unit.frame)
        };
        assert_eq!(has(&world, older), (0, 102), "listed: the new graphic, half way");
        assert_eq!(has(&world, made), (1, 15), "not listed: as it was made");
        world.add_pending_units();
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(has(&loaded, made), (1, 15), "kept by a save");
        let index = world.index_of(made).unwrap();
        world.start_animation(index, IDLE, false);
        assert_eq!(has(&world, made), (0, 100), "its next animation is the new graphic's");
        let index = loaded.index_of(made).unwrap();
        loaded.unit_mut(index).animation_held = false;
        assert_eq!(loaded.advance_animation(index, 100), 1, "a frame");
        assert_eq!(loaded.unit(made).unwrap().made_graphic, 0, "and so is its next frame");
        // A save of version 340 differs from one of such a world in its number alone.
        let length = crate::save::save(&loaded, &mut bytes).unwrap() as usize;
        bytes[4..8].copy_from_slice(&340u32.to_le_bytes());
        let mut third = media_fixture(&techs);
        let mut older = third.world(1);
        crate::save::load(&mut older, &bytes[..length]).unwrap();
        assert_eq!(older.checksum(), loaded.checksum(), "an older save reads as it did");
        assert!(older.units().iter().all(|unit| unit.made_graphic == 0), "none says otherwise");
    }

    /// One research replaces the citizen's graphic, its "made" sound (kind 16) and, through the
    /// citizen's tech (kind 1), its button, for its player alone. The living citizen keeps its
    /// place: frame 15 is half through idle 10..19, and half of idle 100..104's five frames
    /// rounds to even, 2, so frame 102. The graphic is checksummed, and a save carries the
    /// media into a world that checksums the same.
    #[test]
    fn a_tech_replaces_a_classs_media_for_its_player() {
        let sound = Effect { kind: 16, object: 2, sound: 300, ..Effect::default() };
        let button = Effect { kind: 1, tech_id: 9000, button: 77, ..Effect::default() };
        let effects = [graphic(2, 2), sound, button];
        let (mut first, mut second) =
            (media_fixture(&[(9300, 0, &effects)]), media_fixture(&[(9300, 0, &effects)]));
        let mut world = first.world(3);
        let id = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let unit = world.unit_mut(index);
        (unit.animation, unit.frame, unit.animation_held) = (IDLE, 15, false);
        let before = world.checksum();
        assert!(world.grant(1, 9300));
        let citizen = *world.kind(1, 2);
        assert_eq!((citizen.graphic, citizen.animations), (2, world.rules.catalog.graphics[2]));
        assert_eq!((citizen.sounds[0], citizen.sounds[1], citizen.button), (300, 2, 77));
        let tech = *crate::techs::find(world.rules.techs, 9000).unwrap();
        assert_eq!((world.tech_button(1, &tech), world.tech_button(0, &tech)), (77, tech.button));
        assert_eq!(world.kind(0, 2).graphic, 1, "the other player's citizens are as they were");
        assert_eq!(world.unit(id).unwrap().frame, 102, "half way through the new idle");
        assert_ne!(world.checksum(), before, "the graphic is checksummed");
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(*loaded.kind(1, 2), citizen, "the media and the animations kept");
        crate::digest::assert_loaded(&loaded, &mut world);
    }

    /// The place carried to a new graphic, from ten frames to five: the second frame's tenth is
    /// half a frame and the eighth's seven tenths three and a half, which go to the even numbers
    /// (`FUN_005f1463`: the share on the stack, the product stored, 005f14df), 0 and 4.
    #[test]
    fn a_half_frame_goes_to_the_even_one() {
        for (frame, carried) in [(11, 100), (17, 104)] {
            let mut fixture = media_fixture(&[(9300, 0, &[graphic(2, 2)])]);
            let mut world = fixture.world(3);
            let id = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let unit = world.unit_mut(index);
            (unit.animation, unit.frame, unit.animation_held) = (IDLE, frame, false);
            assert!(world.grant(1, 9300));
            assert_eq!(world.unit(id).unwrap().frame, carried, "from {frame}");
        }
    }

    /// A load's epochs install their graphics without moving the frames its file gave: no class
    /// holds a media reference yet (005ba3d6). The port's saves, opened by NeoEE's own code,
    /// keep their builders on the frame saved.
    #[test]
    fn a_load_s_graphics_leave_the_frames() {
        let mut fixture = media_fixture(&[(9300, 0, &[graphic(2, 2)])]);
        let mut world = fixture.world(3);
        let id = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let unit = world.unit_mut(index);
        (unit.animation, unit.frame, unit.animation_held) = (IDLE, 103, false);
        world.recording.loading = true;
        assert!(world.grant(1, 9300));
        world.recording.loading = false;
        assert_eq!(world.kind(1, 2).graphic, 2, "the graphic installed");
        assert_eq!(world.unit(id).unwrap().frame, 103, "the file's frame");
    }

    /// `IsLatestEffect`: with a start in epoch 5, an effect is skipped while a later tech in the
    /// list (here by id, both in the same epoch's range) below the start replaces the same
    /// graphic, unless that tech is disabled; with a start of 0 every effect applies.
    #[test]
    fn a_late_start_applies_only_the_latest_graphic() {
        let techs: [(i32, u8, &[Effect]); 2] =
            [(9300, 1, &[graphic(2, 2)]), (9400, 2, &[graphic(2, 1)])];
        let (mut late, mut disabled, mut early) =
            (media_fixture(&techs), media_fixture(&techs), media_fixture(&techs));
        let mut world = late.world(1);
        world.set_epochs_from_settings(1, 5, 13);
        assert!(world.grant(1, 9300));
        assert_eq!(world.kind(1, 2).graphic, 1, "skipped: 9400 replaces it later");
        let mut world = disabled.world(1);
        world.set_epochs_from_settings(1, 5, 13);
        world.apply_disabled_techs(1, [9400].into_iter());
        assert!(world.grant(1, 9300));
        assert_eq!(world.kind(1, 2).graphic, 2, "the later one is disabled");
        let mut world = early.world(1);
        assert!(world.grant(1, 9300));
        assert_eq!(world.kind(1, 2).graphic, 2, "no epoch lies below a start of 0");
    }

    /// Tech effect kinds 12 to 14 store their graphic as the player's interface graphic
    /// (`TechEffectSetTreeGraphic_005ba383`), kept by a save; another player keeps none (-1).
    #[test]
    fn effect_kinds_12_to_14_set_the_interface_graphic() {
        let set = |kind, graphic| Effect { kind, graphic, ..Effect::default() };
        let mut first = media_fixture(&[(9300, 0, &[set(13, 365)]), (9400, 0, &[set(12, 490)])]);
        let mut second = media_fixture(&[(9300, 0, &[set(13, 365)]), (9400, 0, &[set(12, 490)])]);
        first.players = 3;
        let mut world = first.world(3);
        assert_eq!(world.player(1).unwrap().interface_graphic, -1, "none until one is set");
        assert!(world.grant(1, 9300));
        assert_eq!(world.player(1).unwrap().interface_graphic, 365);
        assert_eq!(world.player(2).unwrap().interface_graphic, -1, "the other player's own");
        assert!(world.grant(1, 9400));
        assert_eq!(world.player(1).unwrap().interface_graphic, 490, "the latest stands");
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        second.players = 3;
        let mut loaded = second.world(3);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.player(1).unwrap().interface_graphic, 490, "kept by a save");
    }

    /// The sound kinds land in `dbobjects` order, and the list order puts an epoch after its
    /// own techs.
    #[test]
    fn sound_slots_and_list_order() {
        let slots = [16, 15, 20, 18, 21, 17].map(|k| super::sound_slot(k).unwrap());
        assert_eq!(slots, [0, 1, 2, 3, 4, 5]);
        assert!(super::sound_slot(19).is_none() && super::sound_slot(6).is_none());
        assert!(super::list_key(9999) < super::list_key(8), "epoch 8 follows its techs");
        assert!(super::list_key(8) < super::list_key(10_000), "and precedes epoch 9's");
    }
}
