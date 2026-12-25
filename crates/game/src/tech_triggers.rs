//! A trigger's technology effect (player effect kind 5, `EESMEffect::Execute` 005ad29b;
//! `notes/economy.md` 4.6.2): the effect either takes a tech away or opens and grants it,
//! as its mode byte (`+0x191`) says.
//!
//! - **Mode 0** takes it away: when the tech makes an object, every living unit of the player
//!   drops that object's tech from its production, the item in production and the queued
//!   ones, with no refund (`ReplaceProductionInPlayerBuildings` 0062f0e8, `FUN_005f16fd` with
//!   100000); then the tree makes the tech obsolete (slot 2, `MakeObsolete` 005bc3de: an epoch
//!   only while it is ahead of the current one, `EETechTreeEpoch::MakeObsolete` 005bdbac).
//! - **Mode 1** on an epoch raises the highest epoch to it when it is higher, through
//!   `SetEpochsFromSettings` (005bc8f6), which also puts the current epoch back to the starting
//!   one, and resets the epoch's node (`ResetState` 005bf31e): no longer obsolete, and
//!   available whatever its count. Nothing is researched.
//! - **Mode 1** on a tech resets its node (every prerequisite bit set, available), opens its
//!   epochs to 0 through 14 (node `+0x14`, `+0x18`), enables it without propagation
//!   (`SetDisabled(0, 0)`), clears its obsolete flag (`SetObsolete(0, 0)`), closes the wonder
//!   gap for a wonder (`tree+0x4f0 = 0`), and researches it through tree slot 4
//!   (`ResearchTech` 005bc4b6): node slot 6 (`MarkResearched` 005bf335), then one count toward
//!   the next epoch when the tech counts, researched now or before.
//!
//! The port keeps a node's reset as an "opened" bit per player and tech (`World::opened`):
//! an opened tech ignores its epochs and prerequisites, and an opened epoch is available
//! within the highest epoch whatever its count.

use crate::techs::EPOCH_COUNT;
use crate::units::Item;
use crate::world::{PLAYER_COUNT_MAX, World};

impl World<'_> {
    /// Runs a trigger's technology effect for `player` on tech `tech_id`: with `grant`
    /// (`+0x191` set) it opens and grants it, else it takes it away (module docs).
    pub fn trigger_tech(&mut self, player: u8, tech_id: i32, grant: bool) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        if self.player(player).is_none() {
            return;
        }
        if !grant {
            self.drop_from_production(player, tech_id);
            self.obsolete_tech(player, tech_id);
        } else if (0..i32::from(EPOCH_COUNT)).contains(&tech_id) {
            self.open_epoch(player, u8::try_from(tech_id).expect("an epoch id"));
        } else {
            self.open_and_research(player, tech_id);
        }
        assert!(self.player(player).is_some(), "the player stays");
        assert!(self.player_state(player).epoch < EPOCH_COUNT, "a current epoch");
    }

    /// Whether tech `position`'s node was reset by a trigger for `player`.
    pub(crate) fn tech_opened(&self, player: u8, position: usize) -> bool {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(position < self.rules.techs.len(), "a tech of the rules");
        self.opened[usize::from(player)][position / 64] >> (position % 64) & 1 == 1
    }

    fn set_opened(&mut self, player: u8, position: usize) {
        self.opened[usize::from(player)][position / 64] |= 1 << (position % 64);
        self.obsolete[usize::from(player)][position / 64] &= !(1 << (position % 64));
        assert!(self.tech_opened(player, position), "opened now");
        assert_eq!(self.obsolete[usize::from(player)][position / 64] >> (position % 64) & 1, 0);
    }

    /// `ReplaceProductionInPlayerBuildings` (0062f0e8) with 100000: each of `player`'s living
    /// units drops the object's tech from its production, the item in production losing its
    /// progress; nothing is refunded (`FUN_005f16fd`).
    fn drop_from_production(&mut self, player: u8, tech_id: i32) {
        let Some(tech) = crate::techs::find(self.rules.techs, tech_id) else { return };
        let Some(class) = usize::try_from(tech.object).ok().and_then(|o| self.rules.classes.get(o))
        else {
            return;
        };
        let made = class.tech_id;
        let mut dropped = 0u32;
        for index in 0..self.unit_count {
            let unit = self.units[crate::map::index(index)];
            let empty = unit.queue_length == 0 || unit.hit_points == 0;
            if unit.owner != player || !unit.alive || empty || self.waits_to_be_added(index) {
                continue;
            }
            // Back to front, as the original walks its vector, so places stay valid.
            for at in (0..usize::from(unit.queue_length)).rev() {
                let item = self.queue(&self.units[crate::map::index(index)])[at];
                let Item::Unit(queued) = item else { continue };
                if self.kind(player, queued).tech_id != made {
                    continue;
                }
                self.queue_remove(index, at);
                if at == 0 {
                    self.units[crate::map::index(index)].production_milliseconds = 0;
                }
                dropped += 1;
            }
        }
        assert!(dropped <= u32::try_from(crate::queues::ITEMS_MAX).expect("small"));
        assert!(tech.object >= 0, "only a tech that makes an object");
    }

    /// `ReplaceProductionInPlayerBuildings` (0062f0e8) as a convert-units effect calls it (kind
    /// 19, `TechEffectConvertUnits` 005ba59d), before it looks for units to convert: in each of
    /// `player`'s living units of a class that makes `from`'s tech, every item of that tech, in
    /// production or queued, becomes `to`'s, what is paid and the time left kept
    /// (`FUN_005f16fd`). So a Clubman waiting as its successor is researched comes out as the
    /// successor. A tech made by no class replaces nothing.
    pub(crate) fn replace_in_production(&mut self, player: u8, from: u16, to: u16) {
        assert_ne!(from, to, "another class");
        let made = self.kind(player, from).tech_id;
        let Some(tech) = crate::techs::find(self.rules.techs, made).copied() else { return };
        let mut replaced = 0u32;
        for index in 0..self.unit_count {
            let unit = &self.units[crate::map::index(index)];
            let makes = unit.queue_length > 0
                && unit.owner == player
                && unit.alive
                && unit.hit_points > 0
                && tech.produced_by(unit.class);
            // The search is of the player's list (006363cd): a building made anew this tick is
            // not on it yet, and keeps the queue it was copied.
            if !makes || self.waits_to_be_added(index) {
                continue;
            }
            for at in 0..usize::from(unit.queue_length) {
                let item = self.queue(&self.units[crate::map::index(index)])[at];
                let Item::Unit(queued) = item else { continue };
                if self.kind(player, queued).tech_id == made {
                    self.queue_set(index, at, Item::Unit(to));
                    replaced += 1;
                }
            }
        }
        assert!(replaced <= u32::try_from(crate::queues::ITEMS_MAX).expect("small"));
    }

    /// Mode 1 on an epoch: the highest epoch raised to it (the current epoch back to the
    /// start with it), then its node reset.
    fn open_epoch(&mut self, player: u8, epoch: u8) {
        assert!(epoch < EPOCH_COUNT, "an epoch");
        if self.highest_epoch(player) < epoch {
            let start = self.starting_epoch(player);
            self.set_epochs_from_settings(player, start, epoch);
        }
        if let Some(position) = self.epoch_tech(epoch) {
            self.set_opened(player, usize::from(position));
        }
        assert!(self.highest_epoch(player) >= epoch, "the epoch is within the highest");
    }

    /// Mode 1 on a tech: reset, opened, enabled, no longer obsolete, the wonder gap closed,
    /// then researched through tree slot 4.
    fn open_and_research(&mut self, player: u8, tech_id: i32) {
        let Ok(position) = self.rules.techs.binary_search_by_key(&tech_id, |t| t.id) else {
            return;
        };
        let tech = self.rules.techs[position];
        self.set_opened(player, position);
        self.set_tech_disabled(player, tech_id, false, false);
        if tech.kind == crate::epochs::WONDER_KIND {
            self.wonder_gaps[usize::from(player)] = 0;
        }
        // `ResearchTech` (005bc4b6): the epoch's `Research` hands a tech to node slot 6, and
        // both "researched now" (0) and "researched before" (2) count toward the next epoch.
        let at = u16::try_from(position).expect("under TECH_COUNT_MAX");
        let before = self.researched(player, at);
        let now = self.mark_researched(player, at);
        if (before || now) && tech.counts_toward_next_epoch {
            self.count_toward_next_epoch(player);
        }
        assert!(!self.tech_disabled(player, tech_id), "enabled");
        assert!(!self.tech_obsolete(player, tech_id), "no longer obsolete");
    }

    /// Tree slot 4 (`ResearchTech` 005bc4b6) on a tech `player` has researched already: node
    /// slot 6 (005bf335) answers 2 for a node it takes (its kind and id, not disabled), and a
    /// counting tech then counts toward the next epoch once more. True if it counted.
    pub(crate) fn count_researched_again(&mut self, player: u8, position: u16) -> bool {
        assert!(self.researched(player, position), "researched before");
        let tech = self.rules.techs[usize::from(position)];
        let counts = tech.counts_toward_next_epoch && self.slot_six_takes(player, position);
        if counts {
            self.count_toward_next_epoch(player);
        }
        assert!(!counts || !tech.is_epoch(), "an epoch counts toward none");
        counts
    }

    /// `CountTowardAdvance` (005bd9b8) on the epoch after the current one, within the highest.
    fn count_toward_next_epoch(&mut self, player: u8) {
        let highest = self.highest_epoch(player);
        let state = self.player_state_mut(player);
        let next = state.epoch + 1;
        if next < EPOCH_COUNT && next <= highest {
            let counter = &mut state.epoch_progress[usize::from(next)];
            *counter = counter.saturating_add(1);
        }
        assert!(self.player_state(player).epoch < EPOCH_COUNT, "a current epoch");
        assert!(highest < EPOCH_COUNT, "an epoch");
    }
}

#[cfg(test)]
mod tests {
    use crate::techs::Tech;
    use crate::world::tests::Fixture;

    /// Epochs 0 to 3, a plain tech 2500 of epoch 1 that counts and needs 1500, and 1500 of
    /// epoch 0; a wonder 4900 of epoch 2.
    fn fixture() -> Fixture {
        let mut fixture = Fixture::new();
        let epoch = |id| Tech { id, advance_required: 2, ..Tech::default() };
        fixture.techs.splice(0..0, (0..4).map(epoch));
        let plain = Tech {
            id: 2500,
            epoch: 1,
            end_epoch: 1,
            prerequisites: [1500, 0, 0, 0],
            counts_toward_next_epoch: true,
            ..Tech::default()
        };
        let wonder = Tech { id: 4900, kind: 4, epoch: 2, ..Tech::default() };
        for added in [Tech { id: 1500, ..Tech::default() }, plain, wonder] {
            let at = fixture.techs.partition_point(|t| t.id < added.id);
            fixture.techs.insert(at, added);
        }
        fixture
    }

    fn find(world: &crate::world::World<'_>, id: i32) -> Tech {
        *world.techs().iter().find(|t| t.id == id).unwrap()
    }

    fn position(world: &crate::world::World<'_>, id: i32) -> u16 {
        u16::try_from(world.techs().iter().position(|t| t.id == id).unwrap()).unwrap()
    }

    /// Mode 1 on a disabled tech of a later epoch with an unmet prerequisite: it is enabled,
    /// researched and counted toward epoch 1, and counted again when granted twice
    /// (`EESMEffect::Execute` 005ad29b, kind 5). Mode 0 then makes it obsolete.
    #[test]
    fn a_trigger_opens_grants_and_takes_away_a_tech() {
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        world.start_epochs(1, 0, 13);
        world.set_tech_disabled(1, 2500, true, false);
        assert!(!world.available(1, &find(&world, 2500)), "disabled, epoch 1, needs 1500");
        world.trigger_tech(1, 2500, true);
        assert!(world.researched(1, position(&world, 2500)), "granted");
        assert!(!world.tech_disabled(1, 2500), "enabled");
        assert_eq!(world.player(1).unwrap().epoch_progress[1], 1, "counted toward epoch 1");
        world.trigger_tech(1, 2500, true);
        assert_eq!(world.player(1).unwrap().epoch_progress[1], 2, "counted again");
        world.trigger_tech(1, 2500, false);
        assert!(world.tech_obsolete(1, 2500), "taken away");
        assert!(!world.tech_obsolete(2, 2500), "another player is untouched");
    }

    /// Mode 1 on an epoch past the highest raises the highest to it, puts the current epoch
    /// back to the start, and opens it whatever its count; mode 0 on an epoch ahead makes
    /// it obsolete. A wonder granted closes the wonder gap.
    #[test]
    fn a_trigger_opens_an_epoch_past_the_highest() {
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        world.start_epochs(1, 0, 1);
        assert!(!world.available(1, &find(&world, 3)), "past the highest");
        world.trigger_tech(1, 3, true);
        assert_eq!(world.highest_epoch(1), 3, "raised");
        assert_eq!(world.player(1).unwrap().epoch, 0, "at the start");
        assert!(world.available(1, &find(&world, 3)), "opened without its count");
        assert!(!world.available(1, &find(&world, 2)), "epoch 2 still needs its count");
        world.trigger_tech(1, 2, false);
        assert!(world.tech_obsolete(1, 2), "an epoch ahead made obsolete");
        world.set_wonder_gap(1, 5);
        world.trigger_tech(1, 4900, true);
        assert_eq!(world.wonder_gaps[1], 0, "the gap closed");
    }

    /// A player not in the game, or a tech the rules lack, changes nothing in either mode
    /// (`EESMEffect::Execute` finds no player or no node and returns).
    #[test]
    fn a_trigger_for_no_one_or_no_tech_changes_nothing() {
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        world.start_epochs(1, 0, 13);
        let before = world.checksum();
        world.trigger_tech(3, 2500, true);
        world.trigger_tech(3, 2500, false);
        world.trigger_tech(1, 77_777, true);
        assert_eq!(world.checksum(), before, "no player 3, no tech 77777");
        assert!(!world.tech_opened(1, usize::from(position(&world, 2500))));
    }

    /// An epoch at or below the highest is not raised to: the current epoch stays where it
    /// is (`SetEpochsFromSettings` 005bc8f6 runs only for a higher one), and its node is
    /// opened all the same.
    #[test]
    fn an_epoch_within_the_highest_leaves_the_current_epoch() {
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        world.start_epochs(1, 2, 3);
        world.trigger_tech(1, 1, true);
        assert_eq!(world.highest_epoch(1), 3, "not lowered");
        assert_eq!(world.player(1).unwrap().epoch, 2, "not put back to the start");
        assert!(world.tech_opened(1, usize::from(position(&world, 1))), "its node reset");
    }

    /// A tech that does not count toward the next epoch is researched without a count;
    /// one that does counts at most once more for each grant, and never past the highest.
    #[test]
    fn only_a_counting_tech_counts_toward_the_next_epoch() {
        let mut first = fixture();
        let mut world = first.world(5);
        world.start_epochs(1, 0, 13);
        world.trigger_tech(1, 1500, true);
        assert!(world.researched(1, position(&world, 1500)));
        assert_eq!(world.player(1).unwrap().epoch_progress[1], 0, "1500 does not count");
        let mut lower = fixture();
        let mut world = lower.world(5);
        world.start_epochs(1, 0, 0);
        world.trigger_tech(1, 2500, true);
        assert_eq!(world.player(1).unwrap().epoch_progress[1], 0, "epoch 1 is past the highest");
    }
}
