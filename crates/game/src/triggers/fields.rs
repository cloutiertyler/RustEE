//! What of the triggers' state decides later play, for the diagnostic digest
//! (`crate::digest::Digest::with_triggers`): everything but the lists a query fills for itself.
//! `Triggers::hash`, which peers compare, keeps its value from version to version and leaves out
//! what the town areas keep, the classes named, the copies kept for a saved game and the
//! set-up.

use super::{Storage, Triggers};
use core::fmt::Debug;

impl Triggers<'_> {
    /// The scenario's records as play has changed them, the lists in use and the clocks. Taken
    /// apart whole, so that a new field does not compile until it is seen or left out here.
    pub(crate) fn decides(&self) -> impl Debug + PartialEq + '_ {
        let Triggers {
            storage,
            triggers,
            members_used,
            town_tiles_used,
            names: _,
            extras: _,
            reapplying,
            pending,
            clock_ms,
            pass_ms,
            cinematic,
            scene,
            setup,
            outcomes,
            report,
            dialogs,
        } = self;
        let Storage {
            triggers: records,
            condition_references,
            effect_references,
            conditions,
            effects,
            objects,
            areas,
            members,
            pending: waiting,
            // Filled by each query before it reads them.
            scratch: _,
            nearby: _,
            deeper: _,
            tiles: _,
            town_tiles,
            names: _,
            extras: _,
            dialogs: _,
        } = storage;
        let records = &records[..crate::map::index(*triggers)];
        let members = &members[..crate::map::index(*members_used)];
        let waiting = &waiting[..crate::map::index(*pending)];
        let town_tiles = &town_tiles[..crate::map::index(*town_tiles_used)];
        assert!(records.len() <= storage.triggers.len(), "triggers of the storage");
        assert!(clock_ms.is_finite() && pass_ms.is_finite(), "clocks");
        let rules = (records, condition_references, effect_references, conditions, effects);
        let lists = (objects, areas, members, waiting, town_tiles);
        let kept = (self.class_names(), self.extras(), reapplying);
        let talk = (self.waiting_dialogs(), dialogs.showing_until_ms);
        (rules, lists, kept, talk, (clock_ms, pass_ms, cinematic, scene), (setup, outcomes, report))
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::digest::{Digest, Part};
    use crate::triggers::{Area, Dialog, Effect, Object, Pending, Storage, Trigger, Triggers};
    use crate::world::tests::Fixture;

    type Change = (&'static str, fn(&mut Triggers<'_>));

    /// Each piece of the triggers' state changed alone changes their part of the digest and no
    /// other; what a query fills for itself does not.
    #[test]
    fn each_change_is_noticed() {
        const CHANGES: [Change; 16] = [
            ("fired", |t| t.storage.triggers[0].fired = true),
            ("hold", |t| t.storage.triggers[0].hold_start_ms += 1),
            ("effect", |t| t.storage.effects[0].kind += 1),
            ("frozen", |t| t.storage.objects[0].frozen = true),
            ("area", |t| t.storage.areas[0].listings += 1),
            ("member", |t| t.members_used += 1),
            ("pending", |t| t.pending += 1),
            ("town tile", |t| t.town_tiles_used += 1),
            ("name", |t| t.names += 1),
            ("extra", |t| t.extras += 1),
            ("reapplying", |t| t.reapplying = true),
            ("clock", |t| t.clock_ms += 50.0),
            ("pass", |t| t.pass_ms += 50.0),
            ("cinematic", |t| t.cinematic = true),
            ("scene", |t| t.scene.end_asked = true),
            ("dialog", |t| t.dialogs.count += 1),
        ];
        let mut fixture = Fixture::new();
        let world = fixture.world(3);
        let digest = |change: Option<fn(&mut Triggers<'_>)>| {
            let mut records = ([Trigger::default()], [Effect::default()], [Object::default()]);
            let mut lists = ([Area::default()], [7u32], [Pending::default()], [9u32]);
            let mut kept = ([Default::default(); 1], [Default::default(); 1], [0u32; 4]);
            let mut talk = [Dialog::default()];
            let [scratch, nearby, deeper, tiles] = &mut kept.2;
            let storage = Storage {
                triggers: &mut records.0,
                condition_references: &mut [],
                effect_references: &mut [],
                conditions: &mut [],
                effects: &mut records.1,
                objects: &mut records.2,
                areas: &mut lists.0,
                members: &mut lists.1,
                pending: &mut lists.2,
                scratch: core::slice::from_mut(scratch),
                nearby: core::slice::from_mut(nearby),
                deeper: core::slice::from_mut(deeper),
                tiles: core::slice::from_mut(tiles),
                town_tiles: &mut lists.3,
                names: &mut kept.0,
                extras: &mut kept.1,
                dialogs: &mut talk,
            };
            let mut triggers = Triggers {
                storage,
                triggers: 1,
                members_used: 0,
                town_tiles_used: 0,
                names: 0,
                extras: 0,
                reapplying: false,
                pending: 0,
                clock_ms: 0.0,
                pass_ms: 0.0,
                cinematic: false,
                scene: Default::default(),
                setup: Default::default(),
                outcomes: [super::super::Outcome::default(); crate::world::PLAYER_COUNT_MAX],
                report: Default::default(),
                dialogs: Default::default(),
            };
            if let Some(change) = change {
                change(&mut triggers);
            }
            Digest::of(&world).with_triggers(&triggers)
        };
        let before = digest(None);
        for (name, change) in CHANGES {
            assert!(digest(Some(change)).differing(&before).eq([Part::Triggers]), "{name}");
        }
        assert_eq!(digest(Some(|t| t.storage.scratch[0] += 1)), before, "a query's own list");
        assert_ne!(Digest::of(&world), before, "the triggers are in the digest");
    }
}
