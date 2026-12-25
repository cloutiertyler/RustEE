//! A player's tech tree as the original walks it (`EETechTree`, `notes/economy.md` 4.6 and 4.9):
//! the walk order over every node, each node's three states, disabling and enabling with what
//! hangs on it (`SetDisabled` 005bf3b3), the tree's entry in the saved-game checksum
//! (`AddChecksum` 005bbb15), and the tree as a scenario or saved game stores it (`SaveState`
//! 005bc632).
//!
//! The states live in the world's bit sets: researched (`node+4`), obsolete (`node+5`, plus the
//! end epoch passed, which node slot 2 also answers) and disabled (`node+0x1e`). Until a stored
//! tree is applied, editor-only techs are disabled by their flag alone, as `Build` (005bec77)
//! sets their `+0x1e`; applying one turns that into bits (`World::build_editor_bits`).

use crate::techs::{EPOCH_COUNT, TECH_COUNT_MAX, Tech};
use crate::world::{PLAYER_COUNT_MAX, World};

/// The epochs' node lists hold ids above this (`EETechTreeEpoch::CollectTechIds` 005bd94c).
const NODE_ID_MIN: i32 = 14;
/// The weight `AddChecksum` gives the first id of its walk; each next one weighs one more.
const CHECKSUM_WEIGHT_FIRST: u32 = 14;
/// A stored tree's fixed words: the epoch count, the wonder gap, the entry count, the current,
/// starting and highest epochs, and one advancement counter per epoch.
const TREE_WORDS_FIXED: u32 = 6 + EPOCH_COUNT as u32;
/// One stored entry: the id and three flag bytes.
const TREE_ENTRY_BYTES: u32 = 4 + 3;
/// The most bytes a stored tree takes.
pub const TREE_BYTES_MAX: u32 = TREE_WORDS_FIXED * 4 + TREE_ENTRY_BYTES * TECH_COUNT;
/// [`TECH_COUNT_MAX`] as a `u32`.
const TECH_COUNT: u32 = 4096;

const _: () = assert!(TECH_COUNT as usize == TECH_COUNT_MAX, "the same bound");

const _: () = assert!(TECH_COUNT_MAX <= u16::MAX as usize, "a position fits a u16");
const _: () = assert!(CHECKSUM_WEIGHT_FIRST == EPOCH_COUNT as u32, "weights start at 14");

/// What `GetTechStates` (005bb2b2) reads of one node.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TechStates {
    /// `node+4`.
    pub researched: bool,
    /// Node slot 2 (005bf028): `node+5`, or the end epoch below the current one.
    pub obsolete: bool,
    /// `node+0x1e`.
    pub disabled: bool,
}

/// Writes into `order` the positions (in `techs`, sorted by id) of every node in the order the
/// tree walks them for its checksum and its save: `CollectAllEpochTechIds` (005bbad8), each
/// epoch's techs with ids above 14 in its node order (the file's, `FUN_005bd6a8`; by id where
/// two share a place), then the 14 epochs themselves, Prehistoric first. Returns how many.
pub fn walk_order(techs: &[Tech], order: &mut [u16; TECH_COUNT_MAX]) -> u32 {
    assert!(techs.len() <= TECH_COUNT_MAX, "a bounded tree");
    assert!(techs.windows(2).all(|w| w[0].id <= w[1].id), "sorted by id");
    let mut count = 0usize;
    for (at, tech) in techs.iter().enumerate() {
        if tech.id > NODE_ID_MIN {
            order[count] = u16::try_from(at).expect("a position fits a u16");
            count += 1;
        }
    }
    order[..count].sort_unstable_by_key(|at| {
        let tech = &techs[usize::from(*at)];
        (tech.file_order, tech.id)
    });
    for epoch in 0..i32::from(EPOCH_COUNT) {
        if let Ok(at) = techs.binary_search_by_key(&epoch, |t| t.id) {
            order[count] = u16::try_from(at).expect("a position fits a u16");
            count += 1;
        }
    }
    assert!(count <= techs.len(), "each node once");
    u32::try_from(count).expect("under TECH_COUNT_MAX")
}

/// The epoch a stored researched entry is counted in when the save leaves out what the start
/// replays (005bc632): an epoch's own id, else the id's thousands less one (truncating, as C
/// divides).
fn saved_epoch(id: i32) -> i32 {
    let epoch = if (0..i32::from(EPOCH_COUNT)).contains(&id) { id } else { id / 1000 - 1 };
    assert!(!(0..i32::from(EPOCH_COUNT)).contains(&id) || epoch == id, "an epoch is its own");
    assert!(epoch >= i32::MIN / 1000 - 1, "a bounded quotient");
    epoch
}

fn put(out: &mut [u8], at: &mut usize, bytes: &[u8]) {
    out[*at..*at + bytes.len()].copy_from_slice(bytes);
    *at += bytes.len();
}

impl World<'_> {
    /// Gives `player`'s editor-only techs their disabled bits, as `Build` set them, once: from
    /// then on the bits alone decide.
    pub(crate) fn build_editor_bits(&mut self, player: u8) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        if self.editor_techs[usize::from(player)] {
            return;
        }
        for (at, tech) in self.rules.techs.iter().enumerate() {
            if tech.editor_only {
                self.disabled[usize::from(player)][at / 64] |= 1 << (at % 64);
            }
        }
        self.editor_techs[usize::from(player)] = true;
        assert!(self.editor_techs[usize::from(player)], "bits from now on");
    }

    /// Whether the node at `position` is disabled for `player` (`node+0x1e`).
    pub(crate) fn disabled_at(&self, player: u8, position: usize) -> bool {
        assert!(position < self.rules.techs.len(), "a tech of the rules");
        let bit = self.disabled[usize::from(player)][position / 64] >> (position % 64) & 1 == 1;
        let editor =
            self.rules.techs[position].editor_only && !self.editor_techs[usize::from(player)];
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        bit || editor
    }

    /// Whether tech `tech_id` is obsolete for `player` (node slot 2, 005bf028): made obsolete
    /// (`node+5`), or its end epoch below the current one.
    pub fn tech_obsolete(&self, player: u8, tech_id: i32) -> bool {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let Ok(at) = self.rules.techs.binary_search_by_key(&tech_id, |t| t.id) else {
            return false;
        };
        let bit = self.obsolete[usize::from(player)][at / 64] >> (at % 64) & 1 == 1;
        let current = self.player_state(player).epoch;
        assert!(current < EPOCH_COUNT, "a current epoch");
        // A node a trigger reset ends in epoch 14 (`crate::tech_triggers`).
        bit || self.rules.techs[at].expired_at(current) && !self.tech_opened(player, at)
    }

    /// The three states of the node at `position` for `player` (`GetTechStates` 005bb2b2). An
    /// epoch is researched once reached: the start researches every epoch to the starting one
    /// (`ResearchStartingEpochs` 005bc54d) and advancing researches the next.
    pub fn tech_states(&self, player: u8, position: u16) -> TechStates {
        let tech = self.rules.techs[usize::from(position)];
        let current = self.player_state(player).epoch;
        let reached = tech.is_epoch() && tech.id <= i32::from(current);
        let states = TechStates {
            researched: reached || self.researched(player, position),
            obsolete: self.tech_obsolete(player, tech.id),
            disabled: self.disabled_at(player, usize::from(position)),
        };
        assert!(usize::from(position) < self.rules.techs.len(), "a tech of the rules");
        assert!(!tech.is_epoch() || tech.end_epoch == EPOCH_COUNT, "epochs never pass");
        states
    }

    /// Sets tech `tech_id`'s disabled flag for `player` to `disabled` (`SetDisabled` 005bf3b3).
    /// With `propagate` (and a tech other than id 0), disabling also disables every tech above
    /// id 14 that names it as a prerequisite, and enabling enables every tech above id 14 it
    /// names, each in turn passing it on; a node already in the state asked stops the walk
    /// there. The original recurses and sets the flag on the way out; for the acyclic shipped
    /// tree that reaches the same nodes as marking them on the way in, as here.
    pub fn set_tech_disabled(&mut self, player: u8, tech_id: i32, disabled: bool, propagate: bool) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        self.build_editor_bits(player);
        let Ok(first) = self.rules.techs.binary_search_by_key(&tech_id, |t| t.id) else { return };
        if self.disabled_at(player, first) == disabled {
            return;
        }
        let mut stack = [0u16; TECH_COUNT_MAX];
        let mut length = 0usize;
        self.set_disabled_bit(player, first, disabled);
        if propagate && tech_id != 0 {
            stack[0] = u16::try_from(first).expect("a position fits a u16");
            length = 1;
        }
        let count = self.rules.techs.len();
        for _ in 0..count {
            if length == 0 {
                break;
            }
            length -= 1;
            let node = self.rules.techs[usize::from(stack[length])];
            for at in 0..count {
                let other = self.rules.techs[at];
                let related = if disabled {
                    other.prerequisites.contains(&node.id)
                } else {
                    node.prerequisites.contains(&other.id)
                };
                if other.id > NODE_ID_MIN
                    && other.id != node.id
                    && related
                    && self.disabled_at(player, at) != disabled
                {
                    self.set_disabled_bit(player, at, disabled);
                    stack[length] = u16::try_from(at).expect("a position fits a u16");
                    length += 1;
                }
            }
        }
        assert_eq!(length, 0, "each node pushed once, so the walk ends");
        assert_eq!(self.disabled_at(player, first), disabled, "the flag as asked");
    }

    fn set_disabled_bit(&mut self, player: u8, position: usize, disabled: bool) {
        let words = &mut self.disabled[usize::from(player)];
        let bit = 1u64 << (position % 64);
        if disabled {
            words[position / 64] |= bit;
        } else {
            words[position / 64] &= !bit;
        }
        assert!(self.editor_techs[usize::from(player)], "editor bits built before any change");
        assert_eq!(self.disabled_at(player, position), disabled, "set");
    }

    /// The tree's entry in the saved-game checksum (`EETechTree::AddChecksum` 005bbb15, added
    /// to the `ESChecksum` as "EETechTree" by `EEPlayer`'s 005568b6): over the walk order, the
    /// sum of id × (researched + 2 × obsolete) × weight, the weight 14 for the first node and
    /// one more for each next, in wrapping 32-bit arithmetic. It is checked only against a
    /// saved game's stored value when the game is loaded (`ReportChecksumComparison`
    /// 0053bb63); no peer compares it, and it is not in the lockstep checksum
    /// (`notes/parity.md`).
    pub fn tech_tree_checksum(&self, player: u8) -> u32 {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let mut order = [0u16; TECH_COUNT_MAX];
        let count = walk_order(self.rules.techs, &mut order);
        let mut sum = 0u32;
        let mut weight = CHECKSUM_WEIGHT_FIRST;
        for position in &order[..crate::map::index(count)] {
            let states = self.tech_states(player, *position);
            let state = u32::from(states.researched) + 2 * u32::from(states.obsolete);
            let id = self.rules.techs[usize::from(*position)].id;
            let id = u32::from_le_bytes(id.to_le_bytes());
            sum = sum.wrapping_add(id.wrapping_mul(state).wrapping_mul(weight));
            weight = weight.wrapping_add(1);
        }
        assert_eq!(weight, CHECKSUM_WEIGHT_FIRST + count, "a weight per node");
        sum
    }

    /// Writes `player`'s tree into `out` as a scenario or saved game stores it
    /// (`EETechTree::SaveState` 005bc632; read back by `LoadState` 005bc1f2): the epoch count
    /// 14, the wonder gap, the entry count, each entry (`i32` id, then researched, obsolete
    /// and disabled bytes) over the walk order, the current, starting and highest epochs, and
    /// each epoch's advancement counter. A node with no state set is left out, and so is one
    /// only researched in an epoch below the start, which the start replays. Returns the bytes
    /// written, or `None` when `out` is too short.
    pub fn saved_tree(&self, player: u8, out: &mut [u8]) -> Option<u32> {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let mut order = [0u16; TECH_COUNT_MAX];
        let count = walk_order(self.rules.techs, &mut order);
        let start = i32::from(self.starting_epoch(player));
        let mut kept = [0u16; TECH_COUNT_MAX];
        let mut kept_count = 0usize;
        for position in &order[..crate::map::index(count)] {
            let states = self.tech_states(player, *position);
            let id = self.rules.techs[usize::from(*position)].id;
            let stays = states.researched && saved_epoch(id) >= start;
            if stays || states.obsolete || states.disabled {
                kept[kept_count] = *position;
                kept_count += 1;
            }
        }
        let entries = u32::try_from(kept_count).expect("under TECH_COUNT_MAX");
        let length = TREE_WORDS_FIXED * 4 + entries * TREE_ENTRY_BYTES;
        if out.len() < crate::map::index(length) {
            return None;
        }
        let state = self.player_state(player);
        let mut at = 0usize;
        put(out, &mut at, &u32::from(EPOCH_COUNT).to_le_bytes());
        put(out, &mut at, &i32::from(self.wonder_gaps[usize::from(player)]).to_le_bytes());
        put(out, &mut at, &entries.to_le_bytes());
        for position in &kept[..kept_count] {
            let states = self.tech_states(player, *position);
            put(out, &mut at, &self.rules.techs[usize::from(*position)].id.to_le_bytes());
            let flags = [states.researched, states.obsolete, states.disabled];
            put(out, &mut at, &flags.map(u8::from));
        }
        put(out, &mut at, &u32::from(state.epoch).to_le_bytes());
        put(out, &mut at, &u32::from(self.starting_epoch(player)).to_le_bytes());
        put(out, &mut at, &u32::from(self.highest_epoch(player)).to_le_bytes());
        for counter in state.epoch_progress {
            put(out, &mut at, &u32::from(counter).to_le_bytes());
        }
        assert_eq!(at, crate::map::index(length), "every byte counted");
        assert!(length <= TREE_BYTES_MAX, "a bounded tree");
        Some(length)
    }
}

#[cfg(test)]
mod tests;
