//! Epochs at the edges of play: starting past the first one, the highest epoch allowed, and the
//! wonder rules (`notes/economy.md` 4.5 to 4.7).
//!
//! A player who starts in a later epoch is given everything before it, as the original's
//! `EETechTree::ResearchStartingEpochs` (005bc54d) gives it: every epoch below the start is
//! researched with every tech in it, free and with its effects, then the starting epoch itself
//! and that epoch's kind-7 techs (the upgrade lines, such as the Maceman). Epoch membership is
//! the original's: a tech with id `1000 × (e + 1) + n` sits in epoch `e`'s node list, whatever
//! its record's epoch says. Nothing replayed counts toward the next epoch; each replayed epoch's
//! advancement counter is set to its requirement, as `EETechTreeEpoch::ResetNodes` sets it.

use crate::scalar::X87;
use crate::techs::{EPOCH_COUNT, Tech};
use crate::world::{PLAYER_COUNT_MAX, World};

/// Upgrade lines: the techs of the starting epoch a late start researches (`kind` 7).
pub const UPGRADE_KIND: i32 = 7;
/// Wonders: available only at the highest epoch or past the gap, priced up by epoch.
pub const WONDER_KIND: i32 = 4;
/// The first and one past the last tech id an epoch's node list holds (`MarkResearched`
/// 005bf335 refuses ids outside them).
const NODE_ID_FIRST: i32 = 1000;
const NODE_ID_END: i32 = 15_000;
/// Kinds a node's research leaves alone (`MarkResearched`): 5 the powers, and 3, which no
/// shipped tech has.
const KIND_UNRESEARCHED: [i32; 2] = [3, crate::techs::POWER_KIND];

const _: () = assert!(NODE_ID_END == NODE_ID_FIRST * (EPOCH_COUNT as i32 + 1));

/// The epoch whose node list holds tech `id` (`EETechTree::virtual_2`, 005bc3de): an epoch's own
/// id below 14, else `id / 1000 − 1`; `None` outside the 14 epochs.
pub fn node_epoch(id: i32) -> Option<u8> {
    let epoch = if (0..i32::from(EPOCH_COUNT)).contains(&id) { id } else { id / 1000 - 1 };
    let found = u8::try_from(epoch).ok().filter(|e| *e < EPOCH_COUNT);
    assert!(found.is_none_or(|e| e < EPOCH_COUNT), "one of the 14 epochs");
    assert!(found.is_some() || !(0..NODE_ID_END).contains(&id) || id < NODE_ID_FIRST, "covered");
    found
}

impl<'a> World<'a> {
    /// Sets `player`'s starting and highest epochs and replays the start
    /// (`EETechTree::SetStartingEpochs` 005bc8d9, then `ResearchStartingEpochs` 005bc54d): the
    /// tree setup a game start runs after the disabled list and before the stored lists.
    pub fn start_epochs(&mut self, player: u8, start: u8, highest: u8) {
        assert!(start < EPOCH_COUNT && highest < EPOCH_COUNT, "epochs run 0 to 13");
        assert!(self.player(player).is_some(), "only players in the game have trees");
        self.starting_epochs[usize::from(player)] = start;
        self.highest_epochs[usize::from(player)] = highest;
        self.research_starting_epochs(player, start);
        // A tree no file stored is refreshed now; a stored one again once its counters are in
        // (`SetUpAtGameStart` 005bc173 refreshes once, after them **[port: a second pass, which
        // only sets bits the stored counters would leave clear in a malformed file]**).
        self.refresh_epochs(player);
        assert_eq!(self.starting_epoch(player), start, "the start as given");
        assert!(start > highest || self.player_state(player).epoch >= start, "reached the start");
    }

    /// Sets the starting, highest and current epochs from the game settings, researching
    /// nothing (`EETechTree::SetEpochsFromSettings` 005bc8f6): a tree without a stored one.
    pub fn set_epochs_from_settings(&mut self, player: u8, start: u8, highest: u8) {
        assert!(start < EPOCH_COUNT && highest < EPOCH_COUNT, "epochs run 0 to 13");
        assert!(self.player(player).is_some(), "only players in the game have trees");
        self.starting_epochs[usize::from(player)] = start;
        self.highest_epochs[usize::from(player)] = highest;
        self.player_state_mut(player).epoch = start;
        self.report_statistic(player, crate::statistics::EPOCH, u32::from(start));
        assert_eq!(self.player_state(player).epoch, start, "current at the start");
        assert_eq!(self.highest_epoch(player), highest, "the cap as given");
    }

    /// `player`'s highest epoch allowed (`EETechTree+0x4ec`).
    pub fn highest_epoch(&self, player: u8) -> u8 {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let highest = self.highest_epochs[usize::from(player)];
        assert!(highest < EPOCH_COUNT, "an epoch");
        highest
    }

    /// Sets `player`'s wonder epoch gap (`EETechTree+0x4f0`), as a stored tree gives it; a
    /// negative gap is no gap, and one past the last epoch never opens by the gap.
    pub fn set_wonder_gap(&mut self, player: u8, gap: i32) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let gap = u8::try_from(gap.clamp(0, i32::from(EPOCH_COUNT))).expect("clamped");
        self.wonder_gaps[usize::from(player)] = gap;
        assert!(self.wonder_gaps[usize::from(player)] <= EPOCH_COUNT, "within the epochs");
    }

    /// Overwrites `player`'s advancement counters with a stored tree's (`LoadAdvanceCounter`
    /// 005bda10, applied by `SetUpAtGameStart` 005bc173 after the replays); availability then
    /// reads them as `EETechTreeEpoch::RefreshAvailability` (005bdcfe) would.
    pub fn restore_advance_counters(&mut self, player: u8, counters: &[u32; EPOCH_COUNT as usize]) {
        assert!(self.player(player).is_some(), "only players in the game have trees");
        let progress = &mut self.player_state_mut(player).epoch_progress;
        for (slot, counter) in progress.iter_mut().zip(counters) {
            *slot = u8::try_from(*counter).unwrap_or(u8::MAX);
        }
        self.refresh_epochs(player);
        let kept = self.player_state(player).epoch_progress;
        assert!(kept.iter().zip(counters).all(|(k, c)| u32::from(*k) == (*c).min(255)));
    }

    /// Advances `player` one epoch unless that passes its highest (`AdvanceOneEpoch` 005bc15d,
    /// the `IncrementEpic` message's execution).
    pub fn advance_one_epoch(&mut self, player: u8) {
        assert!(self.player(player).is_some(), "only players in the game have trees");
        let next = self.player_state(player).epoch + 1;
        if next <= self.highest_epoch(player) {
            self.advance_to_epoch(player, next);
        }
        assert!(self.player_state(player).epoch <= self.highest_epoch(player).max(next - 1));
    }

    /// Makes `epoch` `player`'s current one and replays the epochs up to it, as a late start
    /// does (`AdvanceToEpoch` 005bc893; the epoch cheat too). Ignored below the current epoch.
    pub fn advance_to_epoch(&mut self, player: u8, epoch: u8) {
        assert!(self.player(player).is_some(), "only players in the game have trees");
        if epoch >= EPOCH_COUNT || epoch < self.player_state(player).epoch {
            return;
        }
        self.player_state_mut(player).epoch = epoch;
        if epoch != 0 {
            self.report_statistic(player, crate::statistics::EPOCH, u32::from(epoch));
        }
        self.research_starting_epochs(player, epoch);
        assert!(self.player_state(player).epoch >= epoch, "at least the epoch asked for");
    }

    /// `ResearchStartingEpochs` (005bc54d): each epoch below `start`, reset and researched with
    /// all its techs; the starting epoch reset and researched itself; then its upgrade lines.
    fn research_starting_epochs(&mut self, player: u8, start: u8) {
        assert!(start < EPOCH_COUNT, "an epoch");
        for epoch in 0..start {
            self.reset_epoch(player, epoch);
            self.research_epoch(player, epoch);
            self.research_nodes(player, epoch, None);
        }
        self.reset_epoch(player, start);
        self.research_epoch(player, start);
        self.research_nodes(player, start, Some(UPGRADE_KIND));
        let progress = self.player_state(player).epoch_progress;
        // A computer player's hook empties each reached epoch's counter (`FUN_00486977`).
        assert!(progress[..=usize::from(start)].iter().zip(0u8..).all(|(p, e)| {
            let emptied = *p == 0 && (self.loaded_computer(player) || self.is_computer(player));
            emptied
                || self
                    .epoch_tech(e)
                    .is_none_or(|t| *p >= self.rules.techs[usize::from(t)].advance_required)
        }));
    }

    /// `EETechTreeEpoch::ResetNodes` (005bdcaa): the epoch's advancement counter is set to its
    /// requirement, and its nodes not obsolete are reset (`crate::tech_nodes`).
    fn reset_epoch(&mut self, player: u8, epoch: u8) {
        let required =
            self.epoch_tech(epoch).map_or(0, |t| self.rules.techs[usize::from(t)].advance_required);
        let progress = &mut self.player_state_mut(player).epoch_progress;
        progress[usize::from(epoch)] = progress[usize::from(epoch)].max(required);
        self.reset_epoch_nodes(player, epoch);
        assert!(self.player_state(player).epoch_progress[usize::from(epoch)] >= required);
        assert!(epoch < EPOCH_COUNT, "an epoch");
    }

    /// `ResearchSelf` (005bddf9) through `EETechTreeEpoch::Research` (005bde0f): unless already
    /// researched or past the highest epoch, the epoch is marked, its event runs and it becomes
    /// the current one.
    pub(crate) fn research_epoch(&mut self, player: u8, epoch: u8) {
        let Some(position) = self.epoch_tech(epoch) else { return };
        if epoch > self.highest_epoch(player) || self.researched(player, position) {
            return;
        }
        self.complete_research_counted(player, position, false);
        self.player_state_mut(player).epoch = epoch;
        // `OnResearched` (005bc3b1) then tells the player, whoever asked for the epoch: a file's
        // load reaches it, and so does an advance in play (the `IncrementEpic` message and the
        // epoch cheat, through `AdvanceToEpoch` 005bc893), where a person's epoch times every
        // computer player's catch-up and a computer player's own runs its refresh.
        self.loaded_epoch_researched(player, epoch);
        self.epoch_researched(player, epoch);
        assert!(self.researched(player, position), "the epoch researched");
        assert_eq!(self.player_state(player).epoch, epoch, "the current epoch");
    }

    /// Node slot 6 on each tech of `epoch`'s node list, in id order (`ResearchAll` 005bdd8a, or
    /// with a kind `ResearchTechsOfKind` 005bddbd): each one `mark_researched` takes.
    pub(crate) fn research_nodes(&mut self, player: u8, epoch: u8, kind: Option<i32>) {
        assert!(epoch < EPOCH_COUNT, "an epoch");
        let nodes = self.epoch_nodes(epoch);
        let (from, to) = (nodes.start, nodes.end);
        for position in nodes {
            let tech = self.rules.techs[position];
            if kind.is_none_or(|k| tech.kind == k) {
                let position = u16::try_from(position).expect("under TECH_COUNT_MAX");
                self.mark_researched(player, position);
            }
        }
        assert!(from <= to && to <= self.rules.techs.len(), "a run of the sorted techs");
    }

    /// Node slot 6, `EETechTreeNode::MarkResearched` (005bf335), on a node made available: a
    /// tech with an id in 1000..15000, not of kind 3 or 5, not disabled and not researched yet
    /// is marked researched and its event runs, without counting toward the next epoch.
    /// Prerequisites are not asked: every caller sets the node available first. True if it
    /// was researched now.
    pub fn mark_researched(&mut self, player: u8, position: u16) -> bool {
        let tech = self.rules.techs[usize::from(position)];
        if !self.slot_six_researches(player, position) {
            return false;
        }
        self.complete_research_counted(player, position, false);
        assert!(self.researched(player, position), "researched now");
        assert!(!tech.is_epoch(), "epochs research through their own node");
        true
    }

    /// Whether node slot 6 (`MarkResearched` 005bf335) researches `player`'s tech at
    /// `position`: an id in 1000..15000, not of kind 3 or 5, not disabled (`+0x1e`), and not
    /// researched yet (`+4`, which returns 2).
    pub(crate) fn slot_six_researches(&self, player: u8, position: u16) -> bool {
        let researches =
            self.slot_six_takes(player, position) && !self.researched(player, position);
        assert!(usize::from(position) < self.rules.techs.len(), "a tech of the rules");
        assert!(!researches || !self.researched(player, position), "not researched yet");
        researches
    }

    /// Whether node slot 6 (005bf335) takes `player`'s tech at `position` at all, researched
    /// or not: an id in 1000..15000, not of kind 3 or 5, not disabled. It answers 9 otherwise.
    pub(crate) fn slot_six_takes(&self, player: u8, position: u16) -> bool {
        let tech = self.rules.techs[usize::from(position)];
        let in_range = (NODE_ID_FIRST..NODE_ID_END).contains(&tech.id);
        let takes = in_range
            && !KIND_UNRESEARCHED.contains(&tech.kind)
            && !self.tech_disabled(player, tech.id);
        assert!(!takes || !tech.is_epoch(), "epochs research through their own node");
        assert!(usize::from(position) < self.rules.techs.len(), "a tech of the rules");
        takes
    }

    /// The position of epoch `epoch`'s own tech, when the rules have it.
    pub(crate) fn epoch_tech(&self, epoch: u8) -> Option<u16> {
        assert!(epoch < EPOCH_COUNT, "an epoch");
        let found = self.rules.techs.binary_search_by_key(&i32::from(epoch), |t| t.id).ok();
        assert!(found.is_none_or(|at| self.rules.techs[at].is_epoch()), "an epoch's own tech");
        found.map(|at| u16::try_from(at).expect("under TECH_COUNT_MAX"))
    }

    /// The wonder rule of `EETechTreeNode::IsAvailable` (005bef72): a wonder (kind 4) is
    /// available only at the highest epoch, or once the current epoch stands the gap past the
    /// starting one. True for every other tech.
    pub(crate) fn wonder_open(&self, player: u8, tech: &Tech) -> bool {
        if tech.kind != WONDER_KIND {
            return true;
        }
        let current = self.player_state(player).epoch;
        let past = i32::from(current) - i32::from(self.starting_epoch(player));
        let open = current == self.highest_epoch(player)
            || past >= i32::from(self.wonder_gaps[usize::from(player)]);
        assert!(past.abs() < i32::from(EPOCH_COUNT), "epochs apart");
        assert!(
            !open || current == self.highest_epoch(player) || past >= 0,
            "a gap is not negative"
        );
        open
    }

    /// What a wonder's price is multiplied by (`EETechTreeNode::GetCost` 005be8b4):
    /// `1 + k × (current epoch − the wonder's epoch)`, `k` from `dbworld` row 80, for a wonder
    /// of an epoch past the first; 1 for anything else. Figured on the stack and stored once
    /// (005be956 to 005be96e: `fild` the epochs apart, `fmul` k, `fadd` 1.0, `fmul` the
    /// caller's factor of 1.0, `fstp`).
    pub(crate) fn wonder_factor(&self, player: u8, tech: &Tech) -> f32 {
        if tech.kind != WONDER_KIND || tech.epoch == 0 {
            return 1.0;
        }
        let current = self.player(player).map_or(0, |p| p.epoch);
        let apart = i16::from(current) - i16::from(tech.epoch);
        // `fild`, `fmul`, `fadd`, the caller's 1.0, then the store (005be95e to 005be96e).
        let apart_by = X87::load(f32::from(apart)) * self.rules.combat.wonder_epoch_factor;
        let factor = (apart_by + 1.0f32).store();
        assert!(factor.is_finite(), "a factor");
        assert!(apart.abs() < i16::from(EPOCH_COUNT), "epochs apart");
        factor
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::techs::Tech;
    use crate::world::tests::Fixture;

    /// Epochs 0 to 3 (event-less), tech 1500 in epoch 0, 2500 (a plain tech) and 2600 (an
    /// upgrade line, kind 7) in epoch 1, 3100 (a power) in epoch 2, and a wonder 4900 of
    /// epoch 2, priced 1000 food.
    fn fixture() -> Fixture {
        let mut fixture = Fixture::new();
        let epoch = |id| Tech { id, advance_required: 2, ..Tech::default() };
        let tech = |id, kind, epoch| Tech { id, kind, epoch, ..Tech::default() };
        fixture.techs.splice(0..0, (0..4).map(epoch));
        let wonder = Tech { costs: [0, 0, 1000, 0, 0, 0, 0], object: 4, ..tech(4900, 4, 2) };
        for added in
            [tech(1500, 0, 0), tech(2500, 0, 1), tech(2600, 7, 1), tech(3100, 5, 2), wonder]
        {
            let at = fixture.techs.partition_point(|t| t.id < added.id);
            fixture.techs.insert(at, added);
        }
        fixture
    }

    fn position(world: &crate::world::World<'_>, id: i32) -> u16 {
        u16::try_from(world.techs().iter().position(|t| t.id == id).unwrap()).unwrap()
    }

    /// Starting in epoch 1: epoch 0 and its tech 1500 are researched, then epoch 1 itself and
    /// its upgrade line 2600, but not its plain tech 2500; nothing counts toward epoch 2, and
    /// the replayed epochs' counters stand at their requirement. Two worlds agree.
    #[test]
    fn a_late_start_researches_what_comes_before() {
        let (mut first, mut second) = (fixture(), fixture());
        let mut world = first.world(5);
        let mut other = second.world(5);
        for w in [&mut world, &mut other] {
            w.start_epochs(1, 1, 13);
        }
        let researched = |id| world.researched(1, position(&world, id));
        assert!(researched(0) && researched(1500), "epoch 0 and all in it");
        assert!(researched(1) && researched(2600), "the start and its upgrade line");
        assert!(!researched(2500) && !researched(2), "not the start's plain techs");
        let state = world.player(1).unwrap();
        assert_eq!(state.epoch, 1, "in the starting epoch");
        assert_eq!(state.epoch_progress[..3], [2, 2, 0], "nothing counted toward epoch 2");
        crate::digest::assert_alike(&world, &other);
        assert!(!world.researched(0, position(&world, 1500)), "another slot is untouched");
    }

    /// With the highest epoch at 2, epoch 2 opens on its count and epoch 3 never does; a step
    /// past the highest is refused, and advancing to epoch 2 replays epoch 1 whole (2500 too).
    #[test]
    fn the_highest_epoch_caps_advancement() {
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        world.start_epochs(1, 1, 2);
        let epoch =
            |w: &crate::world::World<'_>, id| *w.techs().iter().find(|t| t.id == id).unwrap();
        world.restore_advance_counters(1, &[2, 2, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert!(world.available(1, &epoch(&world, 2)), "epoch 2 opens on its count");
        world.advance_one_epoch(1);
        assert_eq!(world.player(1).unwrap().epoch, 2, "one epoch on");
        assert!(world.researched(1, position(&world, 2500)), "epoch 1's plain tech replayed");
        assert!(!world.available(1, &epoch(&world, 3)), "past the highest epoch");
        world.advance_one_epoch(1);
        assert_eq!(world.player(1).unwrap().epoch, 2, "the cap holds");
    }

    /// A wonder of epoch 2 is closed to a player starting in epoch 2 with gap 1 until the
    /// player reaches epoch 3 or stands at the highest; its price grows a tenth per epoch past
    /// its own, and a save keeps the cap and gap.
    #[test]
    fn wonders_wait_for_the_gap_and_grow_dearer() {
        let (mut first, mut second) = (fixture(), fixture());
        let mut world = first.world(5);
        world.start_epochs(1, 2, 13);
        let wonder = *world.techs().iter().find(|t| t.id == 4900).unwrap();
        assert!(!world.wonder_open(1, &wonder), "no gap yet");
        world.set_wonder_gap(1, 0);
        assert!(world.wonder_open(1, &wonder), "gap 0 opens at once");
        world.set_wonder_gap(1, 1);
        world.set_epoch(1, 3);
        assert!(world.wonder_open(1, &wonder), "one epoch past the start");
        assert_eq!(world.price(1, 4, &wonder)[2], 1100, "a tenth more one epoch on");
        // Far enough ahead of the player the factor passes 0 and the price with it (`GetCost`
        // holds neither), its nudge up truncated away: -20.0 + 0.0001 is -19.
        let mut ahead = wonder;
        (ahead.epoch, ahead.costs[2]) = (13, 200);
        world.set_epoch(1, 2);
        let factor = world.wonder_factor(1, &ahead);
        assert!((-0.1001..-0.0999).contains(&factor), "eleven tenths less: {factor}");
        assert_eq!(world.price(1, 4, &ahead)[2], -19, "a price below 0");
        world.set_epoch(1, 3);
        // One store of the whole product (005be96e), from the wonder's epoch of 2 to 3.
        let grown = f64::from(world.rules.combat.wonder_epoch_factor) + 1.0;
        #[allow(clippy::cast_possible_truncation, reason = "the one store")]
        let once = grown as f32;
        assert_eq!(world.wonder_factor(1, &wonder).to_bits(), once.to_bits());
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_loaded(&loaded, &mut world);
        assert_eq!(loaded.highest_epoch(1), 13);
    }
}
