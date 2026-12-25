//! The effects that change what no save holds (`EEScenarioManager` `+0x134`, the extra
//! effects): the original keeps a copy of each as it runs (`RecordEffectCopy_0059fe04`), saves
//! the copies after the pools, and runs them again when the saved game starts
//! (`ApplyPendingEffects` 005a2659, nothing recorded meanwhile: `+0x234`).
//!
//! Four effects are recorded: a class change (`SetUnitClassAttribute_005b80ff`, as an effect of
//! its own), a technology (the effect itself, once a player), the population bonus
//! (`TriggerChangeResource_005ac7f5`, resource 8, as the bonus it came to) and the AI variables
//! of the buildings (`TriggerEffectSetAIVariable_005b0581`, cases 30 to 42).

use super::{Effect, Triggers};
use crate::world::{PLAYER_COUNT_MAX, World};
use scenario::triggers::{self as file, Record};

/// Copies kept. A trigger that repeats adds some each time it runs, up to twice a second: one for
/// a technology, one a class for a class change, so forty classes changed by a looping trigger
/// fill this in under an hour, and a single one in a day and a half. The original's list grows
/// without a bound, but play never reads the copies: only a saved game of the original's holds
/// them. So past this many the game goes on, the copies left out are counted
/// (`Report::extras_full`), and writing such a saved game is refused.
pub const EXTRAS_MAX: usize = 1 << 18;

/// How a recorded copy differs from the effect it copies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Change {
    /// The effect as it is: a technology.
    #[default]
    Whole,
    /// An effect of its own, object kind 8 with no object: `owner`'s `class` changed in class
    /// attribute `attribute` by `amount`, added (`operation` 0) or taken away, and never a
    /// percentage: the amount is what the percentage came to.
    Class { owner: u8, class: u16, attribute: u32, operation: u32, amount: u32 },
    /// For `player` alone, the population bonus set to `amount`.
    Population { player: u8, amount: u32 },
    /// For `player` alone: an AI variable.
    Player { player: u8 },
}

/// One recorded copy: the effect's pool index and what changed in the copy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extra {
    pub effect: u32,
    pub change: Change,
}

/// The player spec that names `player` alone (`RecordEffectCopy`'s callers add 6).
pub fn spec_of(player: u8) -> u32 {
    assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
    let spec = u32::from(player) + 6;
    assert!(spec >= 6, "past the six group specs");
    spec
}

impl Triggers<'_> {
    /// Keeps a copy (`RecordEffectCopy_0059fe04`), unless the copies are being run again; one
    /// past the room is counted instead ([`EXTRAS_MAX`]).
    pub(super) fn record(&mut self, extra: Extra) {
        if self.reapplying {
            return;
        }
        let before = self.extras;
        match self.storage.extras.get_mut(crate::map::index(before)) {
            Some(slot) => {
                *slot = extra;
                self.extras += 1;
            }
            None => self.report.extras_full = self.report.extras_full.saturating_add(1),
        }
        assert!(self.extras - before <= 1, "one copy a call");
        assert!(crate::map::index(self.extras) <= self.storage.extras.len(), "in the storage");
    }

    /// The copies recorded since the triggers were loaded, in order; not all of them when
    /// `Report::extras_full` counts any.
    pub fn extras(&self) -> &[Extra] {
        let extras = &self.storage.extras[..crate::map::index(self.extras)];
        assert_eq!(extras.len(), crate::map::index(self.extras), "the copies in use");
        assert!(extras.len() <= self.storage.extras.len(), "within the storage");
        extras
    }

    /// Runs the copies saved in `chunk` again as its game starts (`ApplyPendingEffects`
    /// 005a2659); the caller leaves a scenario's alone, which the original reads and drops
    /// (`IsSkippingExtraEffects_0053db96`). Returns how many there were.
    pub fn reapply(
        &mut self,
        chunk: &[u8],
        (major, minor): (u32, u32),
        world: &mut World<'_>,
    ) -> Result<u32, scenario::Error> {
        let recorded = self.extras;
        self.reapplying = true;
        let mut count = 0u32;
        let read = file::read(chunk, major, minor, &mut |record| {
            if let Record::Extra(effect) = record {
                self.reapply_one(&super::load::effect_from(&effect), world);
                count += 1;
            }
        });
        self.reapplying = false;
        assert_eq!(self.extras, recorded, "nothing is recorded meanwhile");
        let summary = read?;
        assert_eq!(summary.extra, count, "every copy ran");
        Ok(count)
    }

    /// One copy run again: a class change by the class and player it names, the rest as their
    /// effects run.
    fn reapply_one(&mut self, effect: &Effect, world: &mut World<'_>) {
        assert!(self.reapplying, "only while the copies run");
        match (effect.category, effect.kind) {
            (1, 8) => {
                let owner = u8::try_from(effect.class_owner).ok();
                let owner = owner.filter(|o| world.player(*o).is_some());
                let class = u16::try_from(effect.class).ok().filter(|c| *c != 0);
                if let Some(pair) = owner.zip(class) {
                    let change = (effect.attribute_operation, effect.attribute_value);
                    world.change_class_attribute(pair, effect.attribute, change, false);
                }
            }
            (2, 4 | 5) if effect.supported() => {
                self.player_effect((0, effect), world, &mut |_, _| {})
            }
            (6, 5) if effect.supported() => self.ai_effect((0, effect), world),
            _ => {}
        }
        assert!(self.reapplying, "still running the copies");
    }
}
