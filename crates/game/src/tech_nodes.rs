//! Each tech node's prerequisite bits and the moment it is made available, which statistic 22
//! counts (`notes/players.md` 8, `notes/economy.md` 4.5).
//!
//! A node (`EETechTreeNode`, 0x20 bytes in its epoch's list) holds five prerequisite bits at
//! `+0x1c`: bit 1 its epoch, bits 2 to 0x10 the four prerequisite slots of its record
//! (`+0x5c..+0x68`). Its `Build` (005bec77) sets the bit of every slot holding 0 and leaves
//! the epoch's clear. `SatisfyPrerequisite` (005bf283), on a node not yet available (`+6`),
//! sets bit 1 for an epoch id (0 to 13) or the bit of the first slot naming the id; the fifth
//! bit makes the node available and raises statistic 22 by one. `ResetState` (005bf31e) sets
//! all five and the available flag without counting.
//!
//! Who satisfies: an epoch researched (`EETechTreeEpoch::Research` 005bde0f) passes its id to
//! every node of its list before its event runs; the game start's refresh of every epoch
//! (`RefreshAvailability` 005bdcfe, from `SetUpAtGameStart` 005bc173) does so for each epoch
//! within the highest whose advancement counter reached its requirement; and effect kind 8
//! (`TechEffectSatisfyPrerequisite` 005baf56 → `SatisfyPrerequisite` 005bc440 → 005bdc72) passes
//! the researched tech's id to the node its effect names.
//!
//! A list has a node for every record of its epoch in the file, blank ones (id 0) included. A
//! blank node needs nothing and never ends, so its epoch's bit alone makes it available and
//! counts it: all of an epoch's blanks together, when the epoch is researched or refreshed, and
//! none after a reset. The port keeps their flag at the epoch's own position, which has no other
//! use here.
//!
//! The port's availability (`World::available`) still tests the prerequisites as researched,
//! which in the shipped data gives the same answer; these bits give the moment, for the row.

use crate::techs::{EPOCH_COUNT, TECH_COUNT_MAX, Tech};
use crate::world::{PLAYER_COUNT_MAX, RESEARCHED_WORDS, World};

/// The prerequisite bits: the epoch's, then the four slots'.
const PREREQUISITE_BITS: usize = 5;
const ALL_BITS: u8 = 0x1f;
/// One plane per prerequisite bit, then the node's available flag (`+6`).
const PLANES: usize = PREREQUISITE_BITS + 1;
const AVAILABLE_PLANE: usize = PREREQUISITE_BITS;
/// The ids an epoch's node list holds: `1000 × (e + 1)` up to the next thousand.
const NODE_IDS_PER_EPOCH: i32 = 1000;

const _: () = assert!(ALL_BITS == (1 << PREREQUISITE_BITS) - 1);
const _: () = assert!(RESEARCHED_WORDS * 64 == TECH_COUNT_MAX, "a bit per tech position");

/// One player's node bits, a plane of bits per position in the rules' techs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TechNodes {
    planes: [[u64; RESEARCHED_WORDS]; PLANES],
}

impl TechNodes {
    pub const EMPTY: TechNodes = TechNodes { planes: [[0; RESEARCHED_WORDS]; PLANES] };

    fn get(&self, plane: usize, position: u16) -> bool {
        let at = usize::from(position);
        assert!(at < TECH_COUNT_MAX, "a tech position");
        assert!(plane < PLANES, "a plane");
        self.planes[plane][at / 64] >> (at % 64) & 1 == 1
    }

    fn set(&mut self, plane: usize, position: u16) {
        let at = usize::from(position);
        assert!(at < TECH_COUNT_MAX, "a tech position");
        self.planes[plane][at / 64] |= 1 << (at % 64);
        assert!(self.get(plane, position), "set");
    }

    /// The node's five bits (`+0x1c`): those set since, and the slots its record leaves at 0,
    /// which `Build` sets.
    pub fn bits(&self, position: u16, tech: &Tech) -> u8 {
        let mut bits = 0u8;
        for bit in 0..PREREQUISITE_BITS {
            let preset = bit > 0 && tech.prerequisites[bit - 1] == 0;
            if preset || self.get(bit, position) {
                bits |= 1 << bit;
            }
        }
        assert!(bits <= ALL_BITS, "five bits");
        assert!(bits & 1 == 0 || self.get(0, position), "the epoch's bit is never preset");
        bits
    }

    /// Whether the node was made available (`+6`).
    pub fn available(&self, position: u16) -> bool {
        self.get(AVAILABLE_PLANE, position)
    }

    /// The words, every plane in order, for the save.
    pub fn words(&self) -> impl Iterator<Item = u64> + '_ {
        self.planes.iter().flatten().copied()
    }

    /// The node bits from a save's words, as [`TechNodes::words`] wrote them.
    pub fn from_words(words: &[u64; TechNodes::WORDS]) -> TechNodes {
        let mut nodes = TechNodes::EMPTY;
        for (word, saved) in nodes.planes.iter_mut().flatten().zip(words) {
            *word = *saved;
        }
        assert!(nodes.words().eq(words.iter().copied()), "every plane as saved");
        assert_eq!(nodes.words().count(), TechNodes::WORDS, "every plane read");
        nodes
    }

    /// The count of words a save holds for one player.
    pub const WORDS: usize = PLANES * RESEARCHED_WORDS;
}

impl<'a> World<'a> {
    /// `EETechTreeNode::SatisfyPrerequisite` (005bf283): on `player`'s node at `position`,
    /// unless it is available already, sets bit 1 for an epoch id or the bit of the first
    /// prerequisite slot holding `id`; with all five set the node becomes available and
    /// statistic 22 rises by one. Event 0x7d1 it fires is no event (`FUN_005ba072`).
    pub(crate) fn satisfy_prerequisite(&mut self, player: u8, position: u16, id: i32) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let tech = self.rules.techs[usize::from(position)];
        let nodes = &mut self.tech_nodes[usize::from(player)];
        if nodes.available(position) {
            return;
        }
        if (0..i32::from(EPOCH_COUNT)).contains(&id) {
            nodes.set(0, position);
        } else if let Some(slot) = tech.prerequisites.iter().position(|p| *p == id) {
            nodes.set(slot + 1, position);
        }
        if nodes.bits(position, &tech) == ALL_BITS {
            nodes.set(AVAILABLE_PLANE, position);
            self.raise_statistic(player, crate::statistics::TECHS_AVAILABLE, 1);
        }
        assert!(
            !self.tech_nodes[usize::from(player)].available(position)
                || self.tech_nodes[usize::from(player)].bits(position, &tech) == ALL_BITS,
            "an available node has every bit"
        );
    }

    /// `EETechTreeNode::ResetState` (005bf31e), its bits' part: all five set and the node
    /// available, counting nothing.
    pub(crate) fn reset_tech_node(&mut self, player: u8, position: u16) {
        let nodes = &mut self.tech_nodes[usize::from(player)];
        for plane in 0..PLANES {
            nodes.set(plane, position);
        }
        assert!(nodes.available(position), "available now");
        assert_eq!(nodes.bits(position, &self.rules.techs[usize::from(position)]), ALL_BITS);
    }

    /// Marks the node available without its bits (`FUN_005bb8c5`, a stored tree's researched
    /// list: `+6` set before node slot 6).
    pub(crate) fn mark_tech_node_available(&mut self, player: u8, position: u16) {
        assert!(usize::from(position) < self.rules.techs.len(), "a tech of the rules");
        self.tech_nodes[usize::from(player)].set(AVAILABLE_PLANE, position);
        assert!(self.tech_nodes[usize::from(player)].available(position));
    }

    /// `EEPlayer::AddUnit` (005549d1, the calls at 00554a3b and 00554a9b): every unit added to
    /// `player`, a foundation too, marks its class's tech node (class `+0x4e0`, found in the
    /// player's tree `+0x9d4` by `FUN_004019a1`) available (`FUN_005bc927(tech, 1)`: `+6`).
    /// After the tree's slot 4 the original writes 0 back only where it reads 0, so the mark
    /// stands. A class with no tech (an id no epoch list holds) marks nothing. An id from 0 to
    /// 13 would be an epoch's own node, whose `+6` opens the epoch; no class in the data names
    /// one (test `no_class_names_an_epoch_as_its_tech`), and the port marks nothing for it
    /// **[port]**. Returns whether a node was marked.
    pub(crate) fn mark_class_tech_node(&mut self, player: u8, class: u16) -> bool {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let tech_id = self.kind(player, class).tech_id;
        if (0..i32::from(EPOCH_COUNT)).contains(&tech_id) {
            return false;
        }
        let Ok(position) = self.rules.techs.binary_search_by_key(&tech_id, |t| t.id) else {
            return false;
        };
        let position = u16::try_from(position).expect("under TECH_COUNT_MAX");
        self.mark_tech_node_available(player, position);
        assert_eq!(self.rules.techs[usize::from(position)].id, tech_id, "the class's own tech");
        true
    }

    /// The positions of the techs in `epoch`'s node list, in id order.
    pub(crate) fn epoch_nodes(&self, epoch: u8) -> core::ops::Range<usize> {
        assert!(epoch < EPOCH_COUNT, "an epoch");
        let first = NODE_IDS_PER_EPOCH * (i32::from(epoch) + 1);
        let from = self.rules.techs.partition_point(|t| t.id < first);
        let to = self.rules.techs.partition_point(|t| t.id < first + NODE_IDS_PER_EPOCH);
        assert!(from <= to && to <= self.rules.techs.len(), "a run of the sorted techs");
        from..to
    }

    /// Every node of `epoch`'s list satisfies the epoch's bit (`EETechTreeEpoch::Research`
    /// 005bde0f and `RefreshAvailability` 005bdcfe: the loop over `+0x24`).
    pub(crate) fn satisfy_epoch_nodes(&mut self, player: u8, epoch: u8) {
        for position in self.epoch_nodes(epoch) {
            let position = u16::try_from(position).expect("under TECH_COUNT_MAX");
            self.satisfy_prerequisite(player, position, i32::from(epoch));
        }
        let blank = self.mark_blank_nodes(player, epoch);
        if blank > 0 {
            self.raise_statistic(player, crate::statistics::TECHS_AVAILABLE, blank);
        }
        assert!(epoch < EPOCH_COUNT, "an epoch");
    }

    /// Marks the blank nodes of `epoch`'s list available, and returns how many were not.
    fn mark_blank_nodes(&mut self, player: u8, epoch: u8) -> u32 {
        let Some(own) = self.epoch_tech(epoch) else { return 0 };
        let nodes = &mut self.tech_nodes[usize::from(player)];
        if nodes.available(own) {
            return 0;
        }
        nodes.set(AVAILABLE_PLANE, own);
        assert!(nodes.available(own), "marked once");
        assert!(self.rules.techs[usize::from(own)].is_epoch(), "the epoch's own position");
        u32::from(self.rules.techs[usize::from(own)].blank_nodes)
    }

    /// `ResetNodes` (005bdcaa), its nodes' part: every node of `epoch`'s list its slot 2 does
    /// not call obsolete (`+5`, or its end epoch below the current) is reset.
    pub(crate) fn reset_epoch_nodes(&mut self, player: u8, epoch: u8) {
        let current = self.player_state(player).epoch;
        for position in self.epoch_nodes(epoch) {
            let tech = self.rules.techs[position];
            let position = u16::try_from(position).expect("under TECH_COUNT_MAX");
            if !self.tech_obsolete(player, tech.id) && !tech.expired_at(current) {
                self.reset_tech_node(player, position);
            }
        }
        self.mark_blank_nodes(player, epoch);
        assert!(current < EPOCH_COUNT, "an epoch");
    }

    /// The game start's refresh (`SetUpAtGameStart` 005bc173, its last loop): each epoch in
    /// order, within the highest and with its advancement counter at its requirement
    /// (`RefreshAvailability` 005bdcfe), satisfies its nodes' epoch bit.
    pub fn refresh_epochs(&mut self, player: u8) {
        assert!(self.player(player).is_some(), "only players in the game have trees");
        let highest = self.highest_epoch(player);
        for epoch in 0..EPOCH_COUNT {
            let Some(own) = self.epoch_tech(epoch) else { continue };
            let required = self.rules.techs[usize::from(own)].advance_required;
            let progress = self.player_state(player).epoch_progress[usize::from(epoch)];
            if epoch <= highest && progress >= required {
                self.satisfy_epoch_nodes(player, epoch);
            }
        }
        assert!(highest < EPOCH_COUNT, "an epoch");
    }

    /// Effect kind 8 (`TechEffectSatisfyPrerequisite` 005baf56 through the tree's 005bc440 and
    /// the epoch's 005bdc72): the node `target` names, found in its epoch's list, satisfies
    /// `id`. An epoch's own id as the target would index before its list's first node; the
    /// port passes over it **[port: no such effect in the data]**.
    pub(crate) fn satisfy_named(&mut self, player: u8, target: i32, id: i32) {
        let Some(epoch) = crate::epochs::node_epoch(target) else { return };
        if target < NODE_IDS_PER_EPOCH {
            return;
        }
        let found = self.rules.techs.binary_search_by_key(&target, |t| t.id).ok();
        if let Some(position) = found.filter(|p| self.epoch_nodes(epoch).contains(p)) {
            let position = u16::try_from(position).expect("under TECH_COUNT_MAX");
            self.satisfy_prerequisite(player, position, id);
        }
        assert!(epoch < EPOCH_COUNT, "an epoch");
    }
}

#[cfg(test)]
mod tests;
