//! Techs: what each costs and takes, and who can make it (`dbtechtree`; `notes/economy.md` 4).
//!
//! Every tech that is not an empty slot (tech id 0) is loaded from the tech tree into caller
//! storage, sorted by id for lookup. A tech's `u32` list names the objects that produce it (the
//! converter log's "Parents": Rock Thrower lists Barracks and Pagoda).
//!
//! Costs here are the record's base costs; the game variant's epoch and bonus-set factors
//! are applied when a player pays (`crate::variant`).

use crate::world::STOCKPILE_SLOTS;
use db::generated::dbtechtree_tech::Row;

/// Producers kept per tech; the shipped data lists at most three.
pub const PRODUCERS_MAX: usize = 4;
/// The most techs; the shipped tree has 652 in use.
pub const TECH_COUNT_MAX: usize = 4096;
/// Epochs, Prehistoric to Nano (`dbtechtree`'s 14 epoch records).
pub const EPOCH_COUNT: u8 = 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tech {
    pub id: i32,
    /// Costs indexed by resource type, like a stockpile.
    pub costs: [i32; STOCKPILE_SLOTS],
    pub build_milliseconds: u32,
    /// The object it makes, a `dbobjects` position, or -1.
    pub object: i32,
    pub kind: i32,
    /// For a power (kind 5), the `dbcalamity` position it grants (`calamity_index`); else -1.
    pub calamity: i32,
    /// Its `dbbuttons` position: the command panel's icon and slot (`notes/command_panel.md`).
    pub button: i32,
    /// Its hot key: 1..26 for the letters A..Z, else none (`hotkey_index`).
    pub hotkey: i32,
    /// The event it fires when researched, a `dbevents` position.
    pub research_event: i32,
    /// The objects that can produce it, as `dbobjects` positions.
    pub producers: [i32; PRODUCERS_MAX],
    pub producer_count: u8,
    /// The epoch (0..14) it opens in, by its id (`node_epoch`), and the last epoch it is offered in (14: never ends).
    /// The tech is obsolete once the player's epoch is past it (`expired_at`).
    pub epoch: u8,
    pub end_epoch: u8,
    /// Techs it needs first: an id below 14 is an epoch to have reached, 0 needs nothing.
    pub prerequisites: [i32; 4],
    /// Completing it counts toward opening the next epoch (`FUN_005bd9b8`).
    pub counts_toward_next_epoch: bool,
    /// Only the scenario editor offers it.
    pub editor_only: bool,
    /// For an epoch: how many counting techs open it (`epoch_advance_count_required`).
    pub advance_required: u8,
    /// For an epoch: the blank records (id 0) among its techs in the file. Its node list holds a
    /// node for each (`FUN_005bd6a8` builds one a record, found by id less the list's first), and
    /// they count when they are made available (`crate::tech_nodes`).
    pub blank_nodes: u16,
    /// Its record's place in the file, counting every tech and epoch record: an epoch builds
    /// its nodes from the records after it, in file order (`FUN_005bd6a8`, `Build`
    /// 005bec77), and the tree walks them in that order (`crate::tech_tree`).
    pub file_order: u16,
    /// The payment `CanAffordCostEntry` (00556ed1) falls back on: the record's `+0xc0`
    /// (node `+0x38`, read as a resource type), `+0xc4` (`+0x3c`, a statistic row) and `+0xc8`
    /// (`+0x70`, the value that row must reach). `GetCost` also answers the first two as the
    /// costs of resource types 7 and 8, which no stockpile holds. Off (0) in every shipped
    /// record but the epochs' first (4).
    pub alternative: [i32; 3],
}

impl Default for Tech {
    /// An empty slot: no id, nothing to make, in the first epoch and never obsolete.
    fn default() -> Tech {
        let tech = Tech {
            id: 0,
            costs: [0; STOCKPILE_SLOTS],
            build_milliseconds: 0,
            object: -1,
            kind: 0,
            calamity: -1,
            button: -1,
            hotkey: -1,
            research_event: -1,
            producers: [0; PRODUCERS_MAX],
            producer_count: 0,
            epoch: 0,
            end_epoch: EPOCH_COUNT,
            prerequisites: [0; 4],
            counts_toward_next_epoch: false,
            editor_only: false,
            advance_required: 0,
            blank_nodes: 0,
            file_order: 0,
            alternative: [0; 3],
        };
        assert!(tech.end_epoch > tech.epoch);
        assert_eq!(tech.producer_count, 0);
        tech
    }
}

impl Tech {
    /// Whether this is an epoch itself rather than a tech in one.
    pub fn is_epoch(&self) -> bool {
        let epoch = (0..i32::from(EPOCH_COUNT)).contains(&self.id);
        assert!(!epoch || self.object < 0, "epochs make nothing");
        assert!(!epoch || !self.counts_toward_next_epoch, "an epoch does not count toward itself");
        epoch
    }
}

impl Tech {
    /// Whether the end epoch has passed at `epoch`: `ObsoleteExpiredTechs`
    /// (`EETechTreeEpoch` 005bdc1d, run for epochs 0 to the current one by 005bc417 when an
    /// epoch is researched) obsoletes a node whose end epoch (`node+0x18`, the record's raw
    /// `end_epoch`) is strictly below the current epoch. The end epoch itself is the last one
    /// the tech is offered in: the Rock Thrower (end 1) is still trained in the Stone Age.
    pub fn expired_at(&self, epoch: u8) -> bool {
        assert!(epoch < EPOCH_COUNT, "a current epoch");
        assert!(self.end_epoch <= EPOCH_COUNT, "14 means never");
        self.end_epoch < epoch
    }

    /// The record's costs as `EETechTreeNode::GetCost` (005be8b4) takes them at a producer (an
    /// object): the same at every one. `Build` (005bec77) does lay a price per producer in the
    /// record's map, at the record's factors (`+0xe4` to `+0xf0`: 0.0 for Irrigation at object
    /// 698 or the Sea King at the Airport), but no game reads it: as each player's tree is
    /// copied (`EETechTree::CopyFrom_005bc9b1`), a node's assignment (005bf6b3) takes the
    /// source's record, which the two then share, empties its map (005be841) and copies the
    /// prices from the map it has just emptied. So `GetCost` finds none, for anyone (read with
    /// the disassembly; in an emulated game every one of 530 lookups missed).
    pub fn costs_at(&self, _producer: Option<u16>) -> [i32; STOCKPILE_SLOTS] {
        assert!(usize::from(self.producer_count) <= PRODUCERS_MAX, "a bounded list");
        assert!(self.costs[..2].iter().all(|c| *c == 0), "slots 0 and 1 hold no resource");
        self.costs
    }

    pub fn produced_by(&self, object: u16) -> bool {
        assert!(usize::from(self.producer_count) <= PRODUCERS_MAX);
        let producers = &self.producers[..usize::from(self.producer_count)];
        assert!(producers.iter().all(|p| *p >= 0), "producers are dbobjects positions");
        producers.contains(&i32::from(object))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TechError {
    Table(db::Error),
    TooMany,
    /// A record holds a value the simulation can't use (a negative cost or time).
    Invalid(i32),
}

/// The tech kind that grants a power (a calamity) rather than a stat change.
pub const POWER_KIND: i32 = 5;
/// The tech kind of a wall, whose button starts wall placement (`EEUIFMGStatusButton::ButtonUp`
/// 006573d3, mode 6, `notes/command_panel.md` 3.1).
pub const WALL_KIND: i32 = 6;

/// Reads the tech tree file into `techs`, sorted by id, and returns how many are in use.
pub fn load(tree: &[u8], techs: &mut [Tech]) -> Result<u32, TechError> {
    techs.fill(Tech::default());
    let mut count: usize = 0;
    let mut failed = None;
    let mut last: Option<usize> = None;
    let mut own: Option<usize> = None;
    db::variable::frame("dbtechtree.dat", tree, &mut |piece| match piece.kind {
        "tech" => {
            last = None;
            let Some(row) = Row::new(piece.record) else { return };
            if failed.is_some() {
                return;
            }
            if row.tech_id() == 0 {
                if let Some(epoch) = own.and_then(|at| techs.get_mut(at)) {
                    epoch.blank_nodes = epoch.blank_nodes.saturating_add(1);
                }
                return;
            }
            match (convert(&row), techs.get_mut(count)) {
                (Some(tech), Some(slot)) => {
                    *slot = Tech { file_order: order(count), ..tech };
                    last = Some(count);
                    count += 1;
                }
                (None, _) => failed = Some(TechError::Invalid(row.tech_id())),
                (_, None) => failed = Some(TechError::TooMany),
            }
        }
        "epoch" => {
            (last, own) = (None, None);
            let Some(row) = db::generated::dbtechtree_epoch::Row::new(piece.record) else { return };
            if failed.is_some() {
                return;
            }
            match (convert_epoch(&row), techs.get_mut(count)) {
                (Some(tech), Some(slot)) => {
                    *slot = Tech { file_order: order(count), ..tech };
                    (last, own) = (Some(count), Some(count));
                    count += 1;
                }
                (None, _) => failed = Some(TechError::Invalid(row.tech_id())),
                (_, None) => failed = Some(TechError::TooMany),
            }
        }
        "tech_list" | "epoch_list" => {
            if let Some(slot) = last.and_then(|at| techs.get_mut(at)) {
                producers(piece.record.bytes, slot);
            }
        }
        _ => last = None,
    })
    .map_err(TechError::Table)?;
    if let Some(error) = failed {
        return Err(error);
    }
    assert!(count <= techs.len());
    let loaded = &mut techs[..count];
    loaded.sort_unstable_by_key(|tech| tech.id);
    assert!(loaded.windows(2).all(|w| w[0].id <= w[1].id));
    assert!(loaded.iter().all(|tech| tech.id >= 0), "empty slots are skipped");
    Ok(u32::try_from(count).expect("under TECH_COUNT_MAX"))
}

fn convert(row: &Row<'_>) -> Option<Tech> {
    let mut costs = [0i32; STOCKPILE_SLOTS];
    // Resource types: 2 food, 3 wood, 4 stone, 5 gold, 6 iron.
    costs[2] = row.cost_food();
    costs[3] = row.cost_wood();
    costs[4] = row.cost_stone();
    costs[5] = row.cost_gold();
    costs[6] = row.cost_iron();
    if costs.iter().any(|c| *c < 0) {
        return None;
    }
    let tech = Tech {
        id: row.tech_id(),
        costs,
        build_milliseconds: u32::try_from(row.build_time_milliseconds()).ok()?,
        object: if row.creates_object() { row.object() } else { -1 },
        kind: row.kind(),
        calamity: if row.kind() == POWER_KIND { row.calamity_index() } else { -1 },
        button: row.button(),
        hotkey: row.hotkey_index(),
        research_event: row.research_event(),
        epoch: node_epoch(row.tech_id()),
        end_epoch: epoch_number(row.end_epoch()).unwrap_or(EPOCH_COUNT),
        prerequisites: [
            row.prerequisite_tech_id_1(),
            row.prerequisite_tech_id_2(),
            row.prerequisite_tech_id_3(),
            row.prerequisite_tech_id_4(),
        ],
        counts_toward_next_epoch: row.counts_toward_next_epoch(),
        editor_only: row.editor_only(),
        alternative: [row.cost_resource_7(), row.cost_resource_8(), row.node_word_0x70()],
        ..Tech::default()
    };
    assert!(tech.costs.iter().all(|c| *c >= 0));
    assert!(tech.costs[..2].iter().all(|c| *c == 0), "slots 0 and 1 hold no resource");
    Some(tech)
}

/// An epoch record as a tech with the epoch's id (0..14), its cost and time, its event, and
/// how many counting techs open it (`FUN_005bd6a8`).
fn convert_epoch(row: &db::generated::dbtechtree_epoch::Row<'_>) -> Option<Tech> {
    let mut costs = [0i32; STOCKPILE_SLOTS];
    costs[2] = row.cost_food();
    costs[3] = row.cost_wood();
    costs[4] = row.cost_stone();
    costs[5] = row.cost_gold();
    costs[6] = row.cost_iron();
    if costs.iter().any(|c| *c < 0) || !(0..i32::from(EPOCH_COUNT)).contains(&row.tech_id()) {
        return None;
    }
    let tech = Tech {
        id: row.tech_id(),
        costs,
        build_milliseconds: u32::try_from(row.build_time_milliseconds()).ok()?,
        object: -1,
        kind: row.kind(),
        calamity: -1,
        // The Town Center's and the Capitol's panels offer the next epoch as any other tech.
        button: row.button(),
        hotkey: row.hotkey_index(),
        research_event: row.research_event(),
        epoch: epoch_number(row.epoch())?,
        end_epoch: EPOCH_COUNT,
        advance_required: u8::try_from(row.epoch_advance_count_required()).ok()?,
        alternative: [row.cost_resource_7(), row.cost_resource_8(), row.node_word_0x70()],
        ..Tech::default()
    };
    assert!(tech.is_epoch());
    assert!(tech.costs.iter().all(|c| *c >= 0));
    Some(tech)
}

/// A record's place in the file as a tech's [`Tech::file_order`].
fn order(count: usize) -> u16 {
    assert!(count < TECH_COUNT_MAX, "a place in the caller's storage");
    let order = u16::try_from(count).expect("TECH_COUNT_MAX fits a u16");
    assert_eq!(usize::from(order), count);
    order
}

/// The epoch a tech's node opens in (`+0x14`, `EETechTreeNode::Build` 005bec77): its id's
/// thousands less one, whatever the record's own epoch field says, which nothing reads. They
/// differ for some forty shipped records: the Hammer Drilling Rigs (10066) open in epoch 9 though
/// the field says 10, the Nexus carrier (13054) in 12 and not 13. An id below 1000 gives -1 there,
/// open from the start as 0 is.
fn node_epoch(id: i32) -> u8 {
    let epoch = (id / 1000 - 1).clamp(0, i32::from(EPOCH_COUNT) - 1);
    let epoch = u8::try_from(epoch).expect("one of the fourteen");
    assert!(epoch < EPOCH_COUNT, "an epoch");
    assert!(id >= 1000 || epoch == 0, "open from the start");
    epoch
}

/// An epoch field: 0..=14 (14 meaning none, as an end epoch); anything else is invalid.
fn epoch_number(value: i32) -> Option<u8> {
    let epoch = u8::try_from(value).ok().filter(|e| *e <= EPOCH_COUNT)?;
    assert!(epoch <= EPOCH_COUNT);
    assert_eq!(i32::from(epoch), value);
    Some(epoch)
}

/// The list's `u32`s, little-endian, as producing objects; extra entries beyond
/// [`PRODUCERS_MAX`] are dropped (the data has at most three).
fn producers(list: &[u8], tech: &mut Tech) {
    let mut count: usize = 0;
    for word in list.chunks_exact(4).take(PRODUCERS_MAX) {
        let producer = i32::from_le_bytes([word[0], word[1], word[2], word[3]]);
        tech.producers[count] = producer;
        count += 1;
    }
    tech.producer_count = u8::try_from(count).expect("at most PRODUCERS_MAX");
    assert!(count <= PRODUCERS_MAX);
    assert!(count <= list.len() / 4, "one producer per listed word");
}

/// The tech with `id`, by binary search over `load`'s sorted output.
pub fn find(techs: &[Tech], id: i32) -> Option<&Tech> {
    let found = techs.binary_search_by_key(&id, |tech| tech.id).ok().map(|at| &techs[at]);
    assert!(found.is_none_or(|tech| tech.id == id));
    assert!(id == 0 || found.is_none_or(|tech| tech.id != 0), "empty slots are never found");
    found
}

/// Prerequisite frames [`depends_on`] keeps; a deeper chain stops the game.
const DEPENDS_DEPTH_MAX: usize = 64;
/// Steps [`depends_on`] takes at most; a longer walk stops the game.
const DEPENDS_STEPS_MAX: u32 = 1 << 20;

/// Whether `tech` needs `id`, directly or through its prerequisites
/// (`EETechTreeNode::DependsOn` 005bf080, which the scenario editor's tech tree uses to mark a
/// disabled tech's dependents). The original recurses, walking each prerequisite in turn: `id`
/// itself or a prerequisite equal to `id` answers true; a prerequisite equal to the tech's own
/// id, or one no node holds (`FUN_004019a1`), ends that tech's walk false without its later
/// prerequisites; otherwise the prerequisite's own walk comes first. An id below 14 is an
/// epoch, whose prerequisites are 0, the first epoch's own id. The port walks it with a
/// bounded stack.
pub fn depends_on(techs: &[Tech], tech: &Tech, id: i32) -> bool {
    // Each frame: the tech walked and the prerequisite it looks at next.
    let mut stack = [(*tech, 0usize); DEPENDS_DEPTH_MAX];
    let mut depth = 1usize;
    let mut steps = 0u32;
    while depth > 0 && steps < DEPENDS_STEPS_MAX {
        steps += 1;
        let (node, next) = stack[depth - 1];
        if next == 0 && id == node.id {
            return true;
        }
        let Some(prerequisite) = node.prerequisites.get(next).copied() else {
            depth -= 1; // Every prerequisite walked: false, back to the tech that needed it.
            continue;
        };
        stack[depth - 1].1 = next + 1;
        if id == prerequisite {
            return true;
        }
        let found = if prerequisite == node.id { None } else { find(techs, prerequisite) };
        match found {
            Some(needed) => {
                let what = "prerequisites in a chain";
                crate::room::push(what, &mut stack, &mut depth, (*needed, 0));
            }
            // Ends this tech's walk false: the rest of its prerequisites are not looked at.
            _ => depth -= 1,
        }
    }
    assert!(depth <= DEPENDS_DEPTH_MAX, "a bounded stack");
    assert!(depth == 0, "a tech's prerequisites are a walk of more than {steps} steps");
    false
}

#[cfg(test)]
mod tests {
    use super::{Tech, depends_on, node_epoch};

    /// A node opens in its id's epoch (005bec77: `id / 1000 - 1`), not its record's: the Hammer
    /// Drilling Rigs (10066, marked 10) in 9, the Nexus carrier (13054, marked 13) in 12. An id
    /// below 1000 is open from the start.
    #[test]
    fn a_node_s_epoch_is_its_id_s() {
        let epochs = [1001, 1999, 2000, 10066, 13054, 14040, 14].map(node_epoch);
        assert_eq!(epochs, [0, 0, 1, 9, 12, 13, 0]);
    }

    fn tech(id: i32, prerequisites: [i32; 4]) -> Tech {
        Tech { id, prerequisites, ..Tech::default() }
    }

    /// Every producer pays the record's costs, whatever its factor: the per-producer prices are
    /// gone once the players' trees are copied (005bf6b3). NeoEE took Chemical Pesticides' 175
    /// food and 125 wood at object 698, its second producer at factor 0.0, and the Sea King's 100
    /// gold and 100 iron at the Airport (fleet game 1324, ticks 1027 and 1650).
    #[test]
    fn every_producer_pays_the_record_s_costs() {
        let mut costs = [0; super::STOCKPILE_SLOTS];
        (costs[2], costs[3]) = (175, 125);
        let mut tech = Tech { costs, producer_count: 2, ..Tech::default() };
        (tech.producers[0], tech.producers[1]) = (52, 698);
        for producer in [Some(52), Some(698), Some(7), None] {
            assert_eq!(tech.costs_at(producer), costs, "{producer:?}");
        }
    }

    /// Epoch 0 needs nothing (its prerequisites are its own id, 0); 1001 needs epoch 0 and
    /// 1002; 1003 needs 1001, then an unknown 1999, then 1002. 1003 depends on 1001, 1002
    /// (through 1001) and itself; on 1004 not. 1005 needs the unknown 1999 first and then
    /// 1002: the unknown tech ends its walk, so it does not depend on 1002 (005bf080).
    #[test]
    fn dependence_follows_the_prerequisites_in_order() {
        let techs = [
            tech(0, [0; 4]),
            tech(1001, [0, 1002, 0, 0]),
            tech(1002, [0; 4]),
            tech(1003, [1001, 1999, 1002, 0]),
            tech(1004, [0; 4]),
            tech(1005, [1999, 1002, 0, 0]),
        ];
        let of = |id| *super::find(&techs, id).unwrap();
        assert!(depends_on(&techs, &of(1003), 1001), "directly");
        assert!(depends_on(&techs, &of(1003), 1002), "through 1001");
        assert!(depends_on(&techs, &of(1003), 1003), "itself");
        assert!(depends_on(&techs, &of(1003), 0), "the first epoch, through 1001");
        assert!(!depends_on(&techs, &of(1003), 1004));
        assert!(!depends_on(&techs, &of(1005), 1002), "the unknown prerequisite ends it");
        assert!(depends_on(&techs, &of(1005), 1999), "but is itself named");
    }
}
