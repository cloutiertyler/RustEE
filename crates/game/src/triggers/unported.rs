//! What a scenario's triggers use that the port does not simulate yet: the markers the campaign
//! runner (`cargo campaigns`, `notes/private/campaigns.md`) gathers for each trigger, and which
//! triggers
//! end the game. Reading only: nothing here changes what the triggers do.

use super::{
    CHAIN_DEPTH_MAX, Condition, ConditionReference, Effect, EffectReference, Object, Triggers,
};

/// A condition, effect or object a trigger reaches that the port does not simulate. A trigger
/// testing such a condition stays dormant ([`super::Trigger::simulated`]); such an effect runs
/// as [`super::EventKind::Unsupported`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unported {
    Condition(Condition),
    Effect(Effect),
    /// An object whose own tests are not simulated, named by a condition or an effect, or
    /// reached through a parent.
    Object(Object),
    /// An object whose own tests are simulated but whose proximity test names an object the
    /// evaluator does not follow (one testing proximity in turn, or not simulated).
    Proximity(Object),
    /// An object whose parents run deeper than the evaluator walks, or in a cycle.
    Chain(Object),
}

impl Triggers<'_> {
    /// Calls `found` for every condition and effect trigger `index` references that the port
    /// does not simulate, and every object they reach whose tests it does not; nothing for a
    /// trigger past the list.
    pub fn unported(&self, index: u32, found: &mut dyn FnMut(Unported)) {
        let Some(trigger) = self.trigger(index).copied() else { return };
        let mut reported = 0u32;
        for reference in &self.storage.condition_references[trigger.conditions.range()] {
            let Some(condition) =
                self.storage.conditions.get(crate::map::index(reference.condition))
            else {
                continue;
            };
            if !condition.supported() {
                found(Unported::Condition(*condition));
                reported += 1;
            } else if condition.kind == 1 {
                reported += self.unported_objects(condition.object, found);
            }
        }
        for reference in &self.storage.effect_references[trigger.effects.range()] {
            let Some(effect) = self.storage.effects.get(crate::map::index(reference.effect)) else {
                continue;
            };
            if !effect.supported() {
                found(Unported::Effect(*effect));
                reported += 1;
            } else if effect.category == 1 {
                reported += self.unported_objects(effect.object, found);
            }
        }
        // A dormant trigger tests something unsimulated, so it reports at least that.
        assert!(trigger.simulated || reported > 0, "a dormant trigger has a reason");
        assert!(reported <= trigger.conditions.count * 3 + trigger.effects.count * 3 + 64);
    }

    /// Effect `index` of the pool, as an [`super::Event`] names it; `None` past the pool.
    pub fn effect_record(&self, index: u32) -> Option<Effect> {
        let effect = self.storage.effects.get(crate::map::index(index)).copied();
        assert!(effect.is_some() || index > 0, "the built-in effect is always there");
        effect
    }

    /// Trigger `index`'s condition and effect references, for a reader that explains it; empty
    /// past the list.
    pub fn references(&self, index: u32) -> (&[ConditionReference], &[EffectReference]) {
        let Some(trigger) = self.trigger(index).copied() else { return (&[], &[]) };
        let conditions = &self.storage.condition_references[trigger.conditions.range()];
        let effects = &self.storage.effect_references[trigger.effects.range()];
        assert!(conditions.len() == crate::map::index(trigger.conditions.count));
        assert!(effects.len() == crate::map::index(trigger.effects.count));
        (conditions, effects)
    }

    /// Condition `index` of the pool; `None` past it.
    pub fn condition_record(&self, index: u32) -> Option<Condition> {
        let condition = self.storage.conditions.get(crate::map::index(index)).copied();
        assert!(condition.is_some() || index > 0, "the built-in condition is always there");
        condition
    }

    /// Object `index` of the pool; `None` past it.
    pub fn object_record(&self, index: u32) -> Option<Object> {
        let object = self.storage.objects.get(crate::map::index(index)).copied();
        assert!(object.is_none() || crate::map::index(index) < self.storage.objects.len());
        object
    }

    /// The unit ids object `index` holds now (a frozen object's members, the dead among
    /// them), for a reader that explains it; empty past the pool.
    pub fn object_members(&self, index: u32) -> &[u32] {
        let Some(object) = self.storage.objects.get(crate::map::index(index)) else { return &[] };
        let members = &self.storage.members[object.members.range()];
        assert_eq!(members.len(), crate::map::index(object.members.count));
        assert!(members.len() <= self.storage.members.len(), "within the pool");
        members
    }

    /// Whether trigger `index` wins or loses the game for someone when it fires (player
    /// effects 0 and 2, [`super::EventKind::Won`] and [`super::EventKind::Lost`]).
    pub fn ends_game(&self, index: u32) -> bool {
        let Some(trigger) = self.trigger(index) else { return false };
        let ends = self.storage.effect_references[trigger.effects.range()].iter().any(|r| {
            let effect = self.storage.effects.get(crate::map::index(r.effect));
            effect.is_some_and(|e| e.category == 2 && matches!(e.kind, 0 | 2))
        });
        assert!(!ends || trigger.effects.count > 0, "an ending runs an effect");
        ends
    }

    /// Reports the objects up `index`'s parent chain whose tests are not simulated, walking it
    /// as [`Self::object_simulated`] does, so that whatever that rule holds, an object it calls
    /// unsimulated is reported; returns how many it reported.
    fn unported_objects(&self, index: u32, found: &mut dyn FnMut(Unported)) -> u32 {
        let mut reported = 0;
        let mut current = index;
        let mut ended = false;
        for depth in 0..CHAIN_DEPTH_MAX {
            let Some(object) = self.storage.objects.get(crate::map::index(current)) else {
                ended = true;
                break;
            };
            if object.frozen && depth > 0 {
                ended = true;
                break;
            }
            if !object.tests_supported() {
                found(Unported::Object(*object));
                reported += 1;
            } else if !self.tests_simulated(object) {
                found(Unported::Proximity(*object));
                reported += 1;
            }
            if object.frozen || object.parent == 0 {
                ended = true;
                break;
            }
            current = object.parent;
        }
        if !ended {
            let object = self.storage.objects[crate::map::index(index)];
            found(Unported::Chain(object));
            reported += 1;
        }
        assert!(reported <= u32::try_from(CHAIN_DEPTH_MAX).expect("small") + 1);
        assert!(ended || reported > 0, "a chain too long is reported");
        reported
    }
}
