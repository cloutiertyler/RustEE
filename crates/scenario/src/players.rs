//! The players chunk (kind 5, `EEPPlayerHelper`): every player, and every unit each one owns.
//!
//! ```text
//! u32 player count, u32 players in use, u32 local player
//! per player: u32 kind (0 EEPlayer, 1 EEComputerPlayer), then EEPlayer::Load:
//!   upgrades, RTSPlayer::Load (color, name, 128 hash buckets of units), tech tree,
//!   stockpile, groups, statistics, diplomacy, civilization, ... (`notes/`)
//!   and for a computer player its AI: combat, civilization and exploration managers
//! ```
//!
//! Only what a simulation starts from is reported: each player's identity, stockpile, epoch
//! and stances, and each unit's class, tile, id and health. The rest is walked field by field
//! so that the chunk is known to end exactly where the layout says. The layout follows
//! `notes/scenario-players-format.md`; structures that note could not check against the
//! campaign data are rejected as [`Error::Unsupported`] rather than guessed at.

use crate::{Cursor, Error, index};

/// The players a diplomacy table has stances for; every campaign file has exactly this many.
pub const DIPLOMACY_SLOTS: u32 = 17;
/// A player's stances cover every slot, so no file can hold more players than that.
pub const PLAYER_COUNT_MAX: u32 = DIPLOMACY_SLOTS;
/// The hash buckets `RTSPlayer` keeps its units in, by `unit_id % 128`.
pub const UNIT_BUCKETS: u32 = 128;
/// The most unit entries one player may own; the largest campaign player has 11,791.
pub const UNIT_COUNT_MAX: u32 = 1 << 16;
/// The most unit-class upgrades a player records; every campaign player has 574.
pub const UPGRADE_COUNT_MAX: u32 = 4096;
/// The epochs a tech tree tracks; the game asserts its count is at most this.
pub const EPOCH_SLOTS: u32 = 14;
/// The resource slots in a stockpile; every campaign player has seven.
pub const STOCKPILE_SLOTS: u32 = 7;
/// The most elements any other list in the chunk may hold; real ones stay under 1,000.
pub const LIST_COUNT_MAX: u32 = 1 << 16;
/// The saved control groups (`EESavedGroup`) every player stores.
const SAVED_GROUPS: u32 = 20;
/// The largest fixed run of bytes the reader skips at once: the computer player's AI tuning.
const SKIP_BYTES_MAX: u32 = 1024;
/// The bytes `EEUnitGoal::Restore` reads before a goal's own fields.
const GOAL_BASE_BYTES: u32 = 18;

const _: () = assert!(PLAYER_COUNT_MAX <= 255, "an owner is a unit id's top byte");
const _: () = assert!(LIST_COUNT_MAX <= u32::MAX / 64, "a list of 64-byte elements fits a u32");

/// Which class loaded a player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerKind {
    /// `EEPlayer`: the world (index 0) and human players.
    Normal,
    /// `EEComputerPlayer`: an `EEPlayer` followed by its AI's state.
    Computer,
}

/// A player, reported once its whole record has been read.
/// The bytes of one tech tree entry: a `u32` id and three flags.
const TECH_BYTES: u32 = 4 + 3;

/// One entry of a scenario player's tech tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TechState {
    pub id: i32,
    pub researched: bool,
    pub obsolete: bool,
    pub disabled: bool,
}

/// What a player's stored tech tree holds besides its epochs and list (`FUN_005bc1f2`,
/// `notes/economy.md` 4.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tree {
    /// The highest epoch the player may reach (`EETechTree+0x4ec`).
    pub highest_epoch: u32,
    /// The wonder epoch gap (`EETechTree+0x4f0`), the word after the epoch count.
    pub wonder_gap: i32,
    /// Each epoch node's advancement counter (`node+0x48`), Prehistoric first.
    pub advance_counters: [u32; EPOCH_SLOTS as usize],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Player<'a> {
    pub index: u32,
    pub kind: PlayerKind,
    pub name: &'a [u8],
    /// Red, green and blue, each in 0..1.
    pub color: [f32; 3],
    /// Where the colour's three words are.
    pub color_at: u32,
    /// Resource amounts. Slots 0 and 1 are zero in every file; which resource each slot holds
    /// is not yet confirmed.
    pub stockpile: [i32; 7],
    /// The tech tree's current epoch; `None` when the player has no tech tree.
    pub epoch: Option<u32>,
    /// The tech tree's starting epoch (`+0x4e8`, the word after the current one), which the
    /// game variant's epoch factors compare against (`notes/economy.md` 4.4); `None` when the
    /// player has no tech tree.
    pub starting_epoch: Option<u32>,
    /// The rest of the tech tree's state (`FUN_005bc1f2`): the highest epoch, the wonder gap and
    /// each epoch's advancement counter; `None` when the player has no tech tree.
    pub tree: Option<Tree>,
    /// Empty when the scenario does not set one.
    pub civilization: &'a [u8],
    /// The civilization's power codes as the scenario keeps them, little-endian `u32`s
    /// (`(category << 6) | slot`); empty when it keeps none.
    pub powers: &'a [u8],
    /// Where the civilization's record starts (its list's count) and ends (after its name, step
    /// 15), and where step 17's copy of the name starts and ends (a length word, the bytes, a NUL).
    pub civilization_span: (u32, u32),
    pub civilization_again: (u32, u32),
    /// Shared line of sight (`+0xb3f`, step 14): what the player sees, allies that also share
    /// see too. On unless the scenario editor's player panel cleared it.
    pub shared_sight: bool,
    /// Where that flag's byte is.
    pub shared_sight_at: u32,
    /// The tech tree's list (`notes/economy.md` 4.6): read with [`Player::tech_states`].
    pub techs: &'a [u8],
    /// The stance toward each player slot: 0 self or allied, 1 hostile.
    pub diplomacy: [u32; 17],
    /// The custom chat recipients (`+0xb2c[17]`, the byte after each stance), a bit each by
    /// slot, set where the byte is not 0 (`EEMInGameChat::Execute` 004b78c7 tests it so).
    pub chat_custom: u32,
    /// The unit entries the player owns, absent ones included.
    pub unit_count: u32,
    /// Where in the chunk the stockpile's seven `i32`s start, and the diplomacy table's 17
    /// entries (each a `u32` stance and a byte), for editing in place.
    pub stockpile_at: u32,
    pub diplomacy_at: u32,
    /// Where the tech tree's current epoch is, when the player has a tech tree.
    pub epoch_at: Option<u32>,
    /// Where the tech tree's first entry is (each an `i32` id and three flags); meaningful only
    /// when [`Player::techs`] is not empty.
    pub techs_at: u32,
    /// Where the name's length word is (the name follows it, NUL-terminated).
    pub name_at: u32,
    /// The player number (`+0x45c`), the top byte of every id `RTSPlayer::AddUnit` gives; it
    /// equals the player's index in every file.
    pub number: u32,
    /// The serial the next unit added gets (`+0x458`, the counter `RTSPlayer::AddUnit`
    /// advances), and where it is stored.
    pub next_serial: u32,
    pub serial_at: u32,
    /// Where the unit count word is; the 128 buckets follow it.
    pub units_at: u32,
    /// Where the unit-class upgrades start, their count (`crate::upgrade_levels`).
    pub upgrades_at: u32,
    /// A computer player's settings that its cost hook reads; `None` for any other player.
    pub computer: Option<Computer>,
}

/// What `EEComputerPlayer::Load` (004321de, the branch for 0.0xe5 on) restores that decides
/// what a computer player pays (`notes/computer_players.md` 4.2.1): the tuning block's fields,
/// read from the disassembly in the order the loader reads them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Computer {
    /// The Cheat toggle (`+0xefb`): when set, `AdjustCost` scales every price.
    pub cheat: u8,
    /// The difficulty (`+0xba4`): 0 easy, 1 medium, 2 hard.
    pub difficulty: u32,
    /// The unit cost reduction on medium (`+0xbb4`, attribute 67's third value).
    pub cost_reduction_medium: f32,
    /// The unit cost reduction on easy and on hard (`+0xd48`, `+0xd4c`, attribute 96).
    pub cost_reduction_easy: i32,
    pub cost_reduction_hard: i32,
    /// Where the tuning block (step 6 of the note's section 4) starts in the chunk.
    pub tuning_at: u32,
    /// The favourite land, sea and air unit classes (`+0xba8`, `+0xbac`, `+0xbb0`), as
    /// `EEComputerPlayer::Save` (0043ded9) writes them: the land one among the AI's own words,
    /// the sea and air ones as the 27th and 28th of the 32 closing words.
    pub land_favorite: u32,
    pub sea_favorite: u32,
    pub air_favorite: u32,
    /// The Active flag (`+0xef9`): the AI acts.
    pub active: u8,
    /// Where that flag's byte is.
    pub active_at: u32,
    /// The personnel pool (`EECPPersonnel`): where its unit ids (`u32` each) start in the chunk,
    /// and how many; read them with [`Computer::personnel`].
    pub personnel_at: u32,
    pub personnel_count: u32,
}

impl Computer {
    /// The personnel pool's unit ids, in the file's order, from the players chunk `chunk`.
    pub fn personnel<'c>(&self, chunk: &'c [u8]) -> impl Iterator<Item = u32> + 'c {
        let at = index(self.personnel_at);
        assert!(at + index(self.personnel_count) * 4 <= chunk.len(), "read from this chunk");
        assert!(self.personnel_count <= LIST_COUNT_MAX, "a bounded pool");
        let ids = &chunk[at..at + index(self.personnel_count) * 4];
        ids.chunks_exact(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
    }
}

/// Where each field of [`Computer`] lies in the tuning block: 150 scalars, read by
/// `EEComputerPlayer::Load` from 0043bb3c, `+0xefa` first. Checked by data: in every computer
/// player of the user's saved games the medium reduction is 1.0, both integer reductions 1,
/// the nine bytes before the difficulty 1, and the difficulty 0 to 2.
const TUNING_CHEAT: u32 = 438;
/// The closing scalars after the tuning block's pairs: a word, a flag, 32 words.
const CLOSING_BYTES: u32 = 4 + 1 + 32 * 4;
const CLOSING_WORDS_AT: u32 = 4 + 1;
/// The closing word that holds the sea favourite `+0xbac` (the save's order: `+0xca4` to
/// `+0xcbc`, `+0xc3c`, `+0xd3c`, then `+0xbac`, `+0xbb0`, `+0xef0`); the air one follows.
const CLOSING_SEA_FAVORITE: u32 = 26;
const _: () = assert!(CLOSING_WORDS_AT + 4 * (CLOSING_SEA_FAVORITE + 2) <= CLOSING_BYTES);
const TUNING_DIFFICULTY: u32 = 446;
const TUNING_COST_MEDIUM: u32 = 1;
const TUNING_COST_EASY: u32 = 474;
const TUNING_COST_HARD: u32 = 478;
const _: () = assert!(TUNING_COST_HARD + 4 <= TUNING_BYTES, "the fields lie in the block");
/// The tuning block's bytes: 150 scalars, ten of them bytes.
const TUNING_BYTES: u32 = 570;

impl Player<'_> {
    /// The civilization's power codes, in the scenario's order.
    /// The tech tree's entries: a tech id, and whether it is researched (`+0x4a0`), obsolete
    /// (`+0x4b0`) and disabled (`+0x4c0`, the third flag equal to 1).
    pub fn tech_states(&self) -> impl Iterator<Item = TechState> + '_ {
        assert_eq!(self.techs.len() % index(TECH_BYTES), 0, "whole entries");
        assert!(self.techs.len() <= index(TECH_BYTES * LIST_COUNT_MAX), "a bounded list");
        self.techs.chunks_exact(index(TECH_BYTES)).map(|e| TechState {
            id: i32::from_le_bytes([e[0], e[1], e[2], e[3]]),
            researched: e[4] != 0,
            obsolete: e[5] != 0,
            disabled: e[6] == 1,
        })
    }

    pub fn power_codes(&self) -> impl Iterator<Item = u32> + '_ {
        assert_eq!(self.powers.len() % 4, 0, "whole codes");
        assert!(self.powers.len() <= 4 * index(LIST_COUNT_MAX), "a bounded list");
        self.powers.chunks_exact(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
    }
}

/// A present unit. Entries without a unit (only path points, in the campaign) are counted in
/// the [`Summary`] but not reported.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unit {
    /// The owning player's index, which is also the top byte of `unit_id`.
    pub owner: u32,
    /// A position in `dbobjects`.
    pub class_id: u32,
    /// The tile; [`OFF_MAP`] on both axes for a unit off the map, garrisoned say.
    pub tile_x: i32,
    pub tile_y: i32,
    pub unit_id: u32,
    /// Hit points over the class's maximum.
    pub hit_points: f32,
    /// The `EEUnit` resource fields (`EEUnit::Restore` 00616dd5): the resource type (`+0x38`,
    /// 2 food to 6 iron, as the stockpile's slots) and amount (`+0x40`). A resource's are what
    /// it has left; a gatherer's are its load (`notes/citizens.md` 3).
    pub resource_type: u32,
    pub amount: i32,
    /// Whether it is an `EEComplexUnit` (it moves, acts and has goals) or a plain `EEUnit`.
    pub complex: bool,
    /// A complex unit's transformation (step 3 of `EEComplexUnit::Restore`, restored into the
    /// unit's `+0x130`): column vectors stored row by row; its rotation is the unit's facing
    /// (`notes/rendering.md` 8.1.1). Plain units store none.
    pub transform: Option<[f32; 16]>,
    /// Where in the chunk its tile (two `i32`) is stored, and, for a complex unit, its position
    /// (three `f32`, step 3 of `EEComplexUnit::Restore`) and the transformation after it.
    pub tile_at: u32,
    pub position_at: Option<u32>,
    /// Its position, for a complex unit.
    pub position: Option<[f32; 3]>,
    /// Its animation state, for a complex unit (`EEComplexUnit::Restore` 005e191d).
    pub animation: Option<Animation>,
    /// The ids a complex unit names that `EEComplexUnit::ResolveReferences` (005e6024) looks
    /// up once every unit is loaded; [`Links::default`] for a plain unit.
    pub links: Links,
    /// The goal it is pursuing, for a complex unit: the front of goal queue 0 (`u+0x1f0`, the
    /// head `FUN_005efc7c` refreshes; `notes/actions.md` 1), `None` when that queue is empty.
    pub goal: Option<Goal>,
    /// Every goal in all its goal queues, the current one included.
    pub goal_count: u32,
    /// A complex unit's production: the items waiting in its queue (the vector at `+0x4c`,
    /// the first list of step 1 of `EEComplexUnit::Restore`, one tech id each), and the item
    /// in production (`+0x25c`, at 16 in step 5), `None` when it holds the game's 100000.
    /// Plain units have neither.
    pub production_waiting: u32,
    pub production_current: Option<u32>,
    /// A complex unit's mana over its class's maximum (`+0x2d0`, step 12 at byte 39, which
    /// `EEComplexUnit::ConvertLoadedRatios` 005e5e7a turns back into mana) and the countdown to
    /// its next regeneration in milliseconds (`+0x2cc`, the word after it); `None` for a plain
    /// unit.
    pub mana: Option<(f32, i32)>,
    /// A complex unit's morale counters (step 12 at bytes 31 and 35, read as `i32` by
    /// `EEComplexUnit::Restore` 005e191d at 005e5d8c): how many Shield Batteries raise its morale
    /// (`+0x2c4`) and how many battle cries or Ion Pulse Cannons lower it (`+0x2c8`); `None` for
    /// a plain unit.
    pub morale: Option<(i32, i32)>,
    /// Whether a complex unit was made as a copy of another (`+0x343`, the first byte after the
    /// float of step 12), as one is when its owner changes; clear for a plain unit.
    pub copied: bool,
    /// Whether a complex unit's construction is finished (`+0x340`, step 6 at byte 13, the
    /// byte `SetConstructionFinished_005eff65` sets): clear for a building site still being
    /// built; `None` for a plain unit.
    pub finished: Option<bool>,
    /// Where that byte lies in the chunk, for a complex unit.
    pub finished_at: Option<u32>,
    /// The id of a complex unit's action (`+0x1e8`'s, the word after the holder in step 3), 0 for
    /// none; `None` for a plain unit.
    pub action: Option<u32>,
    /// Where its whole entry lies in the chunk: its first byte and the byte after its last.
    pub record: (u32, u32),
}

/// The references a complex unit's record saves by id (`EEComplexUnit::Restore` 005e191d) that
/// decide, as the game loads, whether the unit is stranded (`notes/players.md` 9.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Links {
    /// The unit before it in its chain (`+0x1cc`, step 3): a gate's or an airport's parts are
    /// chained through `EEComplexUnit::SetContainer_005f0533`, which sets this word and the
    /// container's `+0x1d0` together. `u32::MAX` for none ([`Links::names`]).
    pub container: u32,
    /// The unit after it in its chain (`+0x1d0`, step 3), `u32::MAX` for none.
    pub next: u32,
    /// The unit holding it (`+0x1d8`, step 3: the transport or airport whose occupant list
    /// holds it), `u32::MAX` for none.
    pub holder: u32,
    /// The word at `+0x1e0` (step 7), a unit reference released when the unit dies **[gap: what
    /// it names]**; 0 or `u32::MAX` for none ([`Links::refers`]).
    pub reference: u32,
    /// Its occupant list (`+0x6c`, the third id list of step 1, which `FUN_005e8715` fills as
    /// a passenger boards): where the first id lies in the chunk, and how many there are.
    pub occupants_at: u32,
    pub occupant_count: u32,
    /// Where the room left aboard lies in the chunk (`+0x2a4`, step 5's word at 64), which
    /// `EEComplexUnit::LoadOccupant_005e8715` lowers by each passenger's population.
    pub room_at: u32,
}

impl Links {
    /// Whether `id` names a unit: any but -1, the word the game writes for none. 0 is the id of
    /// the world's first unit, gaia's, and is looked up as any other (`ResolveReferences`
    /// 005e6024, `FUN_0053b889`).
    pub fn names(id: u32) -> bool {
        let named = id != u32::MAX;
        assert!(named || id >> 24 == 0xff, "none is no player's");
        named
    }

    /// Whether [`Links::reference`] names a unit.
    pub fn refers(id: u32) -> bool {
        // ORIGINAL BUG: this one word is none when it is 0 too (005e6024, `+0x1e0`), so what the
        // world's first unit launched has no launcher once a saved game is loaded.
        let refers = Links::names(id) && id != 0;
        assert!(!refers || id > 0, "not the first unit");
        refers
    }
}

impl Default for Links {
    /// Links that name no unit, as a plain unit has.
    fn default() -> Links {
        let none = u32::MAX;
        let links = Links {
            container: none,
            next: none,
            holder: none,
            reference: none,
            occupants_at: 0,
            occupant_count: 0,
            room_at: 0,
        };
        assert!(!Links::names(links.holder), "held by none");
        assert!(!Links::refers(links.reference), "nothing referred to");
        links
    }
}

/// Whether `holder`'s occupant list in `chunk` (the unpacked players chunk it was read from)
/// holds `id` (`FUN_0044e4e0`, a find over the list at `+0x70`).
pub fn occupies(chunk: &[u8], holder: &Unit, id: u32) -> bool {
    let mut found = false;
    let count = occupants(chunk, holder, &mut |listed| found |= listed == id);
    assert!(!found || count > 0, "found in a list");
    found
}

/// Hands each id of `holder`'s occupant list (`+0x6c`) to `each`, in list order (the order the
/// passengers boarded, `FUN_005e8715` appending); returns how many. A list outside `chunk`
/// gives none.
pub fn occupants(chunk: &[u8], holder: &Unit, each: &mut dyn FnMut(u32)) -> u32 {
    let links = holder.links;
    assert!(links.occupant_count <= LIST_COUNT_MAX, "bounded when read");
    let start = index(links.occupants_at);
    let end = index(links.occupants_at.saturating_add(links.occupant_count * 4));
    let Some(list) = chunk.get(start..end) else { return 0 };
    assert_eq!(list.len() % 4, 0, "whole ids");
    for word in list.chunks_exact(4) {
        each(u32::from_le_bytes([word[0], word[1], word[2], word[3]]));
    }
    links.occupant_count
}

/// A unit goal as `CreateGoalByType_0062841c` makes it from its type byte and its `Restore`
/// (slot 17) reads it back (`notes/scenario-players-format.md` 3). Object ids are as saved,
/// `u32::MAX` (-1) for none: `RepairPointers` (slot 20) looks each up after every unit is
/// loaded. Only the fields a resumed order needs are kept; the rest are walked over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goal {
    /// 1, `EEUGLocation`: go to a point, in tiles.
    Location {
        point: [f32; 3],
    },
    /// 2, `EEUGAttackUnit`: the target (`+0x30`, which `RepairPointers` looks up first and
    /// whose tile it copies into `+0x34`), and the attacking group (`+0x2c`, cast to a group
    /// whose owner counts its attackers).
    AttackUnit {
        target: u32,
        group: u32,
    },
    /// 3, `EEUGAttackGround`: the point attacked, in tiles.
    AttackGround {
        point: [f32; 3],
    },
    /// 4, `EEUGBuildRepair`: the building raised or repaired (`+0x3c`, which
    /// `RepairBuilding_0060cb04` faces).
    BuildRepair {
        target: u32,
    },
    /// 6, `EEUGGather`: the resource (`+0x38`, any object) and the unit it is carried to
    /// (`+0x3c`, cast to a unit) **[likely]**.
    Gather {
        target: u32,
        site: u32,
    },
    /// 7, `EEUGLoadTransport`, and 12, `EEUGLoadGarrison`: the container (`+0x50`) and how many
    /// passengers the goal gathers.
    LoadTransport {
        container: u32,
        passengers: u32,
    },
    LoadGarrison {
        container: u32,
        passengers: u32,
    },
    /// 8, `EEUGUnloadTransport`: the transport (`+0x20`) and the tile it unloads at (`+0x34`,
    /// `+0x38`, which old files copy into both points) **[likely]**.
    UnloadTransport {
        transport: u32,
        tile: (i32, i32),
    },
    /// 9, `EEUGPatrol`: two words, the first through `FUN_0055d8e5` **[gap: the patrol group]**.
    Patrol {
        first: u32,
        second: u32,
    },
    /// 10, `EEUGExplore`: the tiles still to explore.
    Explore {
        points: u32,
    },
    /// 11, `EEUGCastCalamity`: a unit (`+0x20`), an object (`+0x24`) and three words
    /// **[gap: which is the caster, the target and the power]**.
    CastCalamity {
        unit: u32,
        object: u32,
        words: [i32; 3],
    },
    /// 15, `EEUGHealUnit`: the unit healed (`+0x38`), when the goal has one.
    HealUnit {
        target: Option<u32>,
    },
}

/// The bytes of a `GE3DPoint` and of a two-`i32` point.
const POINT3_BYTES: u32 = 12;
const POINT2_BYTES: u32 = 8;

/// A complex unit's animation state as `EEComplexUnit::Restore` (005e191d) reads it back
/// (`notes/animation.md` 2): the animation index (`+0x260`, step 5), its frame (`+0x178`, step
/// 3), the milliseconds carried toward the next frame or waited of the loop delay (`+0x2fc`,
/// step 5), the hold flag (`+0x337`, step 6) and high mode (`+0x342`, step 3); and beside them
/// the rot timer (`+0x2a8`, at 68 in step 5), which the death actions keep and trigger unit
/// attributes 14 and 15 read (`notes/triggers.md` 5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Animation {
    pub index: u32,
    pub frame: u32,
    pub carried_milliseconds: u32,
    pub held: bool,
    pub high: bool,
    pub rot_milliseconds: u32,
    /// The body's scale (`+0x174`, the float after the high flag in step 3), as its bits: 0
    /// asks for the class's model scale.
    pub scale_bits: u32,
}

/// The tile coordinate of a unit that is not on the map.
pub const OFF_MAP: i32 = -10_000;

/// What the chunk held in all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub players: u32,
    /// Players in use, the world included.
    pub players_in_use: u32,
    /// Probably the local player's index; 1 in every file.
    pub local_player: u32,
    pub computer_players: u32,
    /// Unit entries that hold no unit.
    pub absent_units: u32,
    pub simple_units: u32,
    pub complex_units: u32,
}

/// Reads a whole unpacked players chunk, which must end exactly at its last byte. Calls
/// `units` for every present unit as it is read, and `found` for each player after its units.
pub fn read<'a>(
    chunk: &'a [u8],
    found: &mut dyn FnMut(Player<'a>),
    units: &mut dyn FnMut(Unit),
) -> Result<Summary, Error> {
    // A probe for no player: nothing is looked for.
    let mut probe = Probe { owner: PLAYER_COUNT_MAX, bucket: 0, found: None };
    let summary = read_probing(chunk, found, units, &mut probe)?;
    assert!(probe.found.is_none(), "no player has an index past the last");
    assert!(summary.players <= PLAYER_COUNT_MAX, "checked by the reader");
    Ok(summary)
}

/// One bucket of one player's units to find while reading: where its count word is and where
/// its last entry ends.
#[derive(Clone, Copy, Debug)]
struct Probe {
    owner: u32,
    bucket: u32,
    found: Option<(u32, u32)>,
}

fn read_probing<'a>(
    chunk: &'a [u8],
    found: &mut dyn FnMut(Player<'a>),
    units: &mut dyn FnMut(Unit),
    probe: &mut Probe,
) -> Result<Summary, Error> {
    let mut cursor = Cursor { bytes: chunk, offset: 0 };
    let players = cursor.u32()?;
    let players_in_use = cursor.u32()?;
    let local_player = cursor.u32()?;
    if players > PLAYER_COUNT_MAX || players_in_use > players {
        return Err(Error::Malformed);
    }
    let mut summary = Summary { players, players_in_use, local_player, ..Summary::default() };
    for player_index in 0..players {
        let player = player(&mut cursor, player_index, (units, probe), &mut summary)?;
        assert_eq!(player.index, player_index);
        found(player);
    }
    if !cursor.at_end() {
        return Err(Error::Malformed);
    }
    assert!(summary.computer_players <= summary.players);
    assert!(summary.players_in_use <= PLAYER_COUNT_MAX);
    Ok(summary)
}

fn player<'a>(
    cursor: &mut Cursor<'a>,
    player_index: u32,
    units: (&mut dyn FnMut(Unit), &mut Probe),
    summary: &mut Summary,
) -> Result<Player<'a>, Error> {
    assert!(player_index < PLAYER_COUNT_MAX);
    let kind = match cursor.u32()? {
        0 => PlayerKind::Normal,
        1 => PlayerKind::Computer,
        // The game asserts on kind 3 and has no class for any other.
        _ => return Err(Error::Unsupported),
    };
    skip(cursor, 4 * 10)?;
    let upgrades_at = cursor.offset;
    upgrades(cursor)?;
    let roster = roster(cursor, player_index, units, summary)?;
    assert!(roster.units_at > roster.serial_at, "the units after the serial counter");
    let economy = economy(cursor)?;
    let (civilization, powers, (shared_sight, shared_sight_at), spans) = relations(cursor)?;
    queues(cursor)?;
    let computer = if kind == PlayerKind::Computer {
        summary.computer_players += 1;
        let (personnel_at, personnel_count) = combat_manager(cursor)?;
        civilization_manager(cursor)?;
        Some(Computer { personnel_at, personnel_count, ..computer_tail(cursor)? })
    } else {
        None
    };
    assert!(roster.unit_count <= UNIT_COUNT_MAX);
    assert!(summary.computer_players <= player_index + 1);
    assert_eq!(economy.tree.is_some(), economy.epoch.is_some(), "a tree's state with its epochs");
    Ok(Player {
        index: player_index,
        kind,
        name: roster.name,
        color: roster.color,
        color_at: roster.color_at,
        stockpile: economy.stockpile,
        epoch: economy.epoch,
        starting_epoch: economy.starting_epoch,
        tree: economy.tree,
        civilization,
        powers,
        civilization_span: spans.0,
        civilization_again: spans.1,
        shared_sight,
        shared_sight_at,
        techs: economy.techs,
        diplomacy: economy.diplomacy,
        chat_custom: economy.chat_custom,
        unit_count: roster.unit_count,
        stockpile_at: economy.stockpile_at,
        diplomacy_at: economy.diplomacy_at,
        epoch_at: economy.epoch_at,
        techs_at: economy.techs_at,
        name_at: roster.name_at,
        number: roster.number,
        next_serial: roster.next_serial,
        serial_at: roster.serial_at,
        units_at: roster.units_at,
        upgrades_at,
        computer,
    })
}

/// The unit-class upgrades (`FUN_00627c45`): a count, a word the game ignores, then for each a
/// class id, a name, sixteen levels and a word the game zeroes.
fn upgrades(cursor: &mut Cursor<'_>) -> Result<(), Error> {
    let count = cursor.u32()?;
    if count > UPGRADE_COUNT_MAX {
        return Err(Error::Malformed);
    }
    skip(cursor, 4)?;
    let before = cursor.offset;
    for _ in 0..count {
        skip(cursor, 4)?;
        cursor.string()?;
        skip(cursor, 4 * 16 + 4)?;
    }
    assert!(count <= UPGRADE_COUNT_MAX);
    assert!(cursor.offset - before >= count * (4 + 4 + 4 * 17), "each upgrade has fixed parts");
    Ok(())
}

/// What `RTSPlayer::Load` holds that is reported.
struct Roster<'a> {
    name: &'a [u8],
    name_at: u32,
    color: [f32; 3],
    color_at: u32,
    unit_count: u32,
    number: u32,
    next_serial: u32,
    serial_at: u32,
    units_at: u32,
}

/// `RTSPlayer::Load`: flags, the next unit serial, the player number, color, name, then the
/// units in their 128 hash buckets.
fn roster<'a>(
    cursor: &mut Cursor<'a>,
    owner: u32,
    (units, probe): (&mut dyn FnMut(Unit), &mut Probe),
    summary: &mut Summary,
) -> Result<Roster<'a>, Error> {
    assert!(owner < PLAYER_COUNT_MAX);
    skip(cursor, 1 + 1)?;
    let serial_at = cursor.offset;
    let next_serial = cursor.u32()?;
    // The player number; it equals the player's index in every file.
    let number = cursor.u32()?;
    let color_at = cursor.offset;
    let color = [cursor.f32()?, cursor.f32()?, cursor.f32()?];
    let name_at = cursor.offset;
    let name = cursor.string()?;
    let units_at = cursor.offset;
    let unit_count = cursor.u32()?;
    if unit_count > UNIT_COUNT_MAX {
        return Err(Error::Malformed);
    }
    let mut read: u32 = 0;
    for bucket_index in 0..UNIT_BUCKETS {
        let word_at = cursor.offset;
        let bucket = cursor.u32()?;
        // The stated total bounds every bucket, so a bad count fails before its units are read.
        if bucket > unit_count - read {
            return Err(Error::Malformed);
        }
        for _ in 0..bucket {
            unit(cursor, owner, units, summary)?;
        }
        read += bucket;
        if (probe.owner, probe.bucket) == (owner, bucket_index) {
            probe.found = Some((word_at, cursor.offset));
        }
    }
    if read != unit_count {
        return Err(Error::Malformed);
    }
    skip(cursor, 1)?;
    assert!(read <= UNIT_COUNT_MAX);
    assert!(color.len() == 3 && name.len() <= index(crate::STRING_BYTES_MAX));
    assert!(name_at == serial_at + 4 + 4 + 12, "after the serial, number and colour");
    assert!(units_at > name_at, "the units after the name");
    Ok(Roster {
        name,
        name_at,
        color,
        color_at,
        unit_count,
        number,
        next_serial,
        serial_at,
        units_at,
    })
}

/// One unit entry (`EEPlayer::virtual_12`): a class id, whether a unit follows, and if so
/// whether it is complex, then `RTSUnit::Restore` and `EEUnit::Restore`, and for a complex
/// unit `EEComplexUnit::Restore`'s remainder.
fn unit(
    cursor: &mut Cursor<'_>,
    owner: u32,
    units: &mut dyn FnMut(Unit),
    summary: &mut Summary,
) -> Result<(), Error> {
    let before = cursor.offset;
    let class_id = cursor.u32()?;
    if cursor.u8()? == 0 {
        summary.absent_units += 1;
        assert_eq!(cursor.offset - before, 5);
        return Ok(());
    }
    let complex = cursor.u8()? != 0;
    let tile_at = cursor.offset;
    let (tile_x, tile_y, unit_id) = (cursor.i32()?, cursor.i32()?, cursor.u32()?);
    // Three flag bytes, then `EEUnit::Restore` (00616dd5): the resource type (`+0x38`), the
    // hit points over the class's maximum (`+0x3c`), the resource amount (`+0x40`) and a
    // placeholder word.
    skip(cursor, 3)?;
    let resource_type = cursor.u32()?;
    let hit_points = cursor.f32()?;
    let amount = cursor.i32()?;
    skip(cursor, 4)?;
    assert_eq!(cursor.offset - before, 4 + 1 + 1 + 15 + 16, "the simple unit's fixed size");
    let (mut production, mut mana, mut morale) = ((0, None), None, None);
    let (mut finished, mut finished_at, mut action) = (None, None, None);
    let mut copied = false;
    let (transform, position_at, position, animation, (goal, goal_count), links) = if complex {
        summary.complex_units += 1;
        let read = complex_unit(cursor)?;
        let (p, a) = (read.position, read.animation);
        production = read.production;
        mana = Some(read.mana);
        morale = Some(read.morale);
        copied = read.copied;
        finished = Some(read.finished.0);
        finished_at = Some(read.finished.1);
        action = Some(read.action);
        (Some(read.transform), Some(read.position_at), Some(p), Some(a), read.goals, read.links)
    } else {
        summary.simple_units += 1;
        (None, None, None, None, (None, 0), Links::default())
    };
    assert!(complex || production == (0, None), "plain units produce nothing");
    assert_eq!(complex, mana.is_some(), "only complex units keep mana");
    assert_eq!(complex, morale.is_some(), "only complex units keep morale counters");
    assert_eq!(complex, finished.is_some(), "only complex units are built");
    assert!(goal.is_none() || goal_count > 0, "a current goal is one of the unit's goals");
    assert!(owner < PLAYER_COUNT_MAX);
    assert_eq!(complex, transform.is_some(), "complex units carry a transformation");
    assert!(tile_at > before && tile_at + 12 <= cursor.offset, "the tile is inside the record");
    assert!(position_at.is_none_or(|p| p > tile_at), "the position follows the tile");
    let found = Unit {
        owner,
        class_id,
        tile_x,
        tile_y,
        unit_id,
        hit_points,
        resource_type,
        amount,
        complex,
        transform,
        tile_at,
        position_at,
        position,
        animation,
        links,
        goal,
        goal_count,
        production_waiting: production.0,
        production_current: production.1,
        mana,
        morale,
        copied,
        finished,
        finished_at,
        action,
        record: (before, cursor.offset),
    };
    units(found);
    Ok(())
}

/// A cursor over `bytes`, for other modules' tests.
#[cfg(test)]
pub(crate) fn tests_cursor(bytes: &[u8]) -> Cursor<'_> {
    Cursor { bytes, offset: 0 }
}

/// One unit entry read from `cursor` (owner 1), for other modules' tests.
#[cfg(test)]
pub(crate) fn tests_unit(cursor: &mut Cursor<'_>) -> Result<Unit, Error> {
    let mut found = None;
    unit(cursor, 1, &mut |u| found = Some(u), &mut Summary::default())?;
    found.ok_or(Error::Malformed)
}

/// Moves unit `unit_id` by `(dx, dy)` whole tiles in an unpacked players chunk, in place: its
/// tile, and for a complex unit the translation of its transformation (where its position is
/// kept; the position fields before it hold zeros in the campaign). Its height and facing are
/// kept; the game places units on the ground when it loads them **[likely]**. Returns whether
/// a unit had that id.
pub fn move_unit(chunk: &mut [u8], unit_id: u32, (dx, dy): (i32, i32)) -> Result<bool, Error> {
    let mut found = None;
    read(chunk, &mut |_| {}, &mut |u| {
        if u.unit_id == unit_id && found.is_none() {
            found = Some(u);
        }
    })?;
    let Some(unit) = found else { return Ok(false) };
    assert_eq!(unit.unit_id, unit_id, "the unit asked for");
    assert!(index(unit.tile_at) + 8 <= chunk.len(), "its tile is in the chunk");
    if unit.tile_x == OFF_MAP {
        return Err(Error::Unsupported);
    }
    let (x, y) = (
        unit.tile_x.checked_add(dx).ok_or(Error::Malformed)?,
        unit.tile_y.checked_add(dy).ok_or(Error::Malformed)?,
    );
    let at = index(unit.tile_at);
    chunk[at..at + 4].copy_from_slice(&x.to_le_bytes());
    chunk[at + 4..at + 8].copy_from_slice(&y.to_le_bytes());
    if let (Some(position_at), Some(transform)) = (unit.position_at, unit.transform) {
        // The transformation follows the 12 position bytes; x and y translate at 3 and 7.
        #[allow(clippy::cast_precision_loss, reason = "tile offsets are small")]
        for (slot, delta) in [(3usize, dx as f32), (7, dy as f32)] {
            let field = index(position_at + 12) + slot * 4;
            chunk[field..field + 4].copy_from_slice(&(transform[slot] + delta).to_le_bytes());
            let written = f32::from_le_bytes(chunk[field..field + 4].try_into().expect("four"));
            assert_eq!(written.to_bits(), (transform[slot] + delta).to_bits(), "translated");
        }
    }
    assert_eq!(&chunk[at..at + 4], &x.to_le_bytes(), "the tile is written");
    assert!(unit.complex == unit.position_at.is_some(), "complex units have a position");
    Ok(true)
}

/// Finds player `player` (its slot index) in an unpacked players chunk.
pub(crate) fn find_player<'a>(chunk: &'a [u8], player: u32) -> Result<Option<Player<'a>>, Error> {
    let mut found = None;
    read(
        chunk,
        &mut |p| {
            if p.index == player && found.is_none() {
                found = Some(p);
            }
        },
        &mut |_| {},
    )?;
    assert!(found.is_none_or(|p| p.index == player), "the player asked for");
    assert!(found.is_none_or(|p| index(p.diplomacy_at) < chunk.len()), "inside the chunk");
    Ok(found)
}

/// Sets player `player`'s amount in stockpile slot `slot` (0 to 6) in an unpacked players
/// chunk, in place. Returns whether the chunk has that player.
pub fn set_stockpile(chunk: &mut [u8], player: u32, slot: u32, amount: i32) -> Result<bool, Error> {
    if slot >= STOCKPILE_SLOTS {
        return Err(Error::Malformed);
    }
    let Some(start) = find_player(chunk, player)?.map(|p| p.stockpile_at) else {
        return Ok(false);
    };
    let at = index(start + 4 * slot);
    chunk[at..at + 4].copy_from_slice(&amount.to_le_bytes());
    let again = find_player(chunk, player)?.expect("still there");
    assert_eq!(again.stockpile[index(slot)], amount, "the slot reads back");
    assert_eq!(again.stockpile_at, start, "nothing moved");
    Ok(true)
}

/// Sets player `player`'s stance toward slot `other` (0 to 16; 0 self or allied, 1 hostile)
/// in an unpacked players chunk, in place. Returns whether the chunk has that player.
pub fn set_stance(chunk: &mut [u8], player: u32, other: u32, stance: u32) -> Result<bool, Error> {
    if other >= DIPLOMACY_SLOTS {
        return Err(Error::Malformed);
    }
    let Some(start) = find_player(chunk, player)?.map(|p| p.diplomacy_at) else {
        return Ok(false);
    };
    let at = index(start + 5 * other);
    chunk[at..at + 4].copy_from_slice(&stance.to_le_bytes());
    let again = find_player(chunk, player)?.expect("still there");
    assert_eq!(again.diplomacy[index(other)], stance, "the stance reads back");
    assert_eq!(again.diplomacy_at, start, "nothing moved");
    Ok(true)
}

/// Sets the number of players in use (the second word of the chunk's header, the world
/// included) in an unpacked players chunk, in place: what the editor's Max Players combo box
/// chooses (`EESECBMaxPlayer`, `FUN_00563d1b`: N players make N + 1 in use). Returns whether
/// the count changed; a count of no player, or past the chunk's players, is refused.
pub fn set_players_in_use(chunk: &mut [u8], in_use: u32) -> Result<bool, Error> {
    let mut cursor = Cursor { bytes: chunk, offset: 0 };
    let players = cursor.u32()?;
    let before = cursor.u32()?;
    if in_use == 0 || in_use > players || players > PLAYER_COUNT_MAX {
        return Err(Error::Malformed);
    }
    if before == in_use {
        return Ok(false);
    }
    chunk[4..8].copy_from_slice(&in_use.to_le_bytes());
    let again = cursor_in_use(chunk)?;
    assert_eq!(again, in_use, "the count reads back");
    assert!(again <= players, "never past the chunk's players");
    Ok(true)
}

/// The players in use that an unpacked players chunk's header holds.
fn cursor_in_use(chunk: &[u8]) -> Result<u32, Error> {
    let mut cursor = Cursor { bytes: chunk, offset: 4 };
    cursor.u32()
}

/// Sets player `player`'s start epoch (0 to 13, as the game counts them) in an unpacked
/// players chunk, in place: the tree's current and starting epochs, and its highest, the end
/// epoch, when that comes before it (the editor's Start Epoch box, `SetEpochsFromSettings`
/// 005bc8f6 with the end box as `EESEEChangeStartEpoch` 00568f75 leaves it). Returns
/// whether the chunk has that player; a player without a tech tree is refused.
pub fn set_epoch(chunk: &mut [u8], player: u32, epoch: u32) -> Result<bool, Error> {
    let Some(end) = find_player(chunk, player)?.map(|p| p.tree.map_or(0, |t| t.highest_epoch))
    else {
        return if epoch < EPOCH_SLOTS { Ok(false) } else { Err(Error::Malformed) };
    };
    set_epochs(chunk, player, (epoch, end.max(epoch)))
}

/// Sets player `player`'s start and end epochs (0 to 13, the end no earlier than the start) in
/// an unpacked players chunk, in place, as `EETechTree::SetEpochsFromSettings_005bc8f6` sets
/// the tree's `+0x4e4` and `+0x4e8` to the one and `+0x4ec` to the other. Returns whether the
/// chunk has that player; a player without a tech tree is refused.
pub fn set_epochs(chunk: &mut [u8], player: u32, (start, end): (u32, u32)) -> Result<bool, Error> {
    if start >= EPOCH_SLOTS || end < start {
        return Err(Error::Malformed);
    }
    let Some(found) = find_player(chunk, player)?.map(|p| p.epoch_at) else { return Ok(false) };
    let at = index(found.ok_or(Error::Unsupported)?);
    for (word, epoch) in chunk[at..at + 12].chunks_exact_mut(4).zip([start, start, end]) {
        word.copy_from_slice(&epoch.to_le_bytes());
    }
    let again = find_player(chunk, player)?.expect("still there");
    assert_eq!((again.epoch, again.starting_epoch), (Some(start), Some(start)), "read back");
    assert_eq!(again.tree.map(|t| t.highest_epoch), Some(end), "the end reads back");
    Ok(true)
}

/// Sets whether player `player` shares its line of sight (`+0xb3f`, the editor's Shared LOS box)
/// in an unpacked players chunk, in place. Returns whether the chunk has that player.
pub fn set_shared_sight(chunk: &mut [u8], player: u32, shared: bool) -> Result<bool, Error> {
    let Some(at) = find_player(chunk, player)?.map(|p| p.shared_sight_at) else {
        return Ok(false);
    };
    chunk[index(at)] = u8::from(shared);
    let again = find_player(chunk, player)?.expect("still there");
    assert_eq!(again.shared_sight, shared, "the flag reads back");
    assert_eq!(again.shared_sight_at, at, "nothing moved");
    Ok(true)
}

/// Sets the disabled flag (`+0x4c0`, an entry's third) of each tech `states` names in player
/// `player`'s stored tree, in an unpacked players chunk, as `EETechTree::SaveState` (005bc632)
/// stores the nodes `EETechTreeNode::SetDisabled` changed: only a node with a state set has an
/// entry, so a tech disabled for the first time gains one (after the others **[port]**: the
/// original keeps its walk's order, and the loader finds each by its id) and one left with no
/// state loses its own. The chunk goes into `out` and its length is returned, or `None` when
/// the chunk has no such player; a player without a tech tree is refused, and so is an id
/// named twice.
pub fn set_techs_disabled(
    chunk: &[u8],
    player: u32,
    states: &[(i32, bool)],
    out: &mut [u8],
) -> Result<Option<u32>, Error> {
    let Some(found) = find_player(chunk, player)? else { return Ok(None) };
    if found.epoch.is_none() {
        return Err(Error::Unsupported);
    }
    if states.len() > index(LIST_COUNT_MAX)
        || (1..states.len()).any(|at| states[..at].iter().any(|s| s.0 == states[at].0))
    {
        return Err(Error::Malformed);
    }
    let (first, entry_bytes) = (index(found.techs_at), index(TECH_BYTES));
    let last = first + found.techs.len();
    out.get_mut(..first).ok_or(Error::Malformed)?.copy_from_slice(&chunk[..first]);
    let (mut at, mut count) = (first, 0u32);
    let mut put = |entry: [u8; 7]| -> Result<(), Error> {
        let target = out.get_mut(at..at + entry_bytes).ok_or(Error::Malformed)?;
        target.copy_from_slice(&entry);
        (at, count) = (at + entry_bytes, count + 1);
        Ok(())
    };
    let entry_of = |e: &[u8]| -> [u8; 7] { e.try_into().expect("an entry's bytes") };
    let id_of = |e: &[u8; 7]| i32::from_le_bytes([e[0], e[1], e[2], e[3]]);
    for mut entry in found.techs.chunks_exact(entry_bytes).map(entry_of) {
        if let Some((_, disabled)) = states.iter().find(|s| s.0 == id_of(&entry)) {
            entry[6] = u8::from(*disabled);
            if entry[4..] == [0; 3] {
                continue;
            }
        }
        put(entry)?;
    }
    let held = |id: i32| found.techs.chunks_exact(entry_bytes).any(|e| id_of(&entry_of(e)) == id);
    for (id, _) in states.iter().filter(|s| s.1 && !held(s.0)) {
        let [a, b, c, d] = id.to_le_bytes();
        put([a, b, c, d, 0, 0, 1])?;
    }
    if count > LIST_COUNT_MAX {
        return Err(Error::Malformed);
    }
    let length = at + (chunk.len() - last);
    out.get_mut(at..length).ok_or(Error::Malformed)?.copy_from_slice(&chunk[last..]);
    out[first - 4..first].copy_from_slice(&count.to_le_bytes());
    let again = find_player(&out[..length], player)?.expect("still there");
    assert_eq!(again.techs.len(), index(count) * entry_bytes, "the entries written");
    let off = |id: i32| again.tech_states().any(|t| t.id == id && t.disabled);
    assert!(states.iter().all(|s| off(s.0) == s.1), "the states read back");
    Ok(Some(u32::try_from(length).expect("a chunk's length")))
}

/// A computer player's eight check boxes on the editor's AI page, in the page's order (the row's
/// controls `+0x34` to `+0x50`, strings 0x504c to 0x5053).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    Active,
    Cheat,
    Attack,
    Defend,
    Build,
    Explore,
    Ignore,
    Gather,
}

impl Toggle {
    pub const ALL: [Toggle; 8] = [
        Toggle::Active,
        Toggle::Cheat,
        Toggle::Attack,
        Toggle::Defend,
        Toggle::Build,
        Toggle::Explore,
        Toggle::Ignore,
        Toggle::Gather,
    ];

    /// Where the flag is in the chunk: the Active one by itself, the others among the nine
    /// bytes at 437 of the tuning block, which `EEComputerPlayer::Save` (0043ded9) writes in
    /// the order `+0xefc`, `+0xefb`, `+0xf00`, `+0xefe`, `+0xefd`, `+0xeff`, `+0xf01`, `+0xef4`,
    /// `+0xf02`.
    fn at(self, computer: &Computer) -> u32 {
        let byte = match self {
            Toggle::Active => return computer.active_at,
            Toggle::Build => 0,
            Toggle::Cheat => 1,
            Toggle::Defend => 2,
            Toggle::Explore => 4,
            Toggle::Gather => 5,
            Toggle::Attack => 7,
            Toggle::Ignore => 8,
        };
        assert!(byte < 9, "one of the nine");
        assert!(computer.tuning_at > computer.active_at, "the block follows the Active flag");
        computer.tuning_at + TUNING_FLAGS_AT + byte
    }
}

/// Where the tuning block's nine flags are, and its citizen share (`+0xbdc`, the 26th of its
/// words after the byte `+0xefa`) and that share's flag (`+0xf01`, the seventh of the nine).
const TUNING_FLAGS_AT: u32 = 437;
const CITIZEN_SHARE_AT: u32 = 1 + 25 * 4;
const CITIZEN_SHARE_FLAG_AT: u32 = TUNING_FLAGS_AT + 6;

/// Player `player`'s AI page: the eight boxes and the Citizen Percentage slider, 0 to 100;
/// `None` for a player that is not a computer.
pub fn computer_page(chunk: &[u8], player: u32) -> Result<Option<([bool; 8], u32)>, Error> {
    let Some(computer) = find_player(chunk, player)?.and_then(|p| p.computer) else {
        return Ok(None);
    };
    let toggles = Toggle::ALL.map(|t| chunk[index(t.at(&computer))] != 0);
    let at = index(computer.tuning_at + CITIZEN_SHARE_AT);
    let share = f32::from_le_bytes(chunk[at..at + 4].try_into().expect("four bytes"));
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "held to 0..100")]
    let percent = (share * 100.0).clamp(0.0, 100.0) as u32;
    assert!(percent <= 100, "the slider's range");
    assert_eq!(toggles[0], computer.active != 0, "the Active flag's place");
    Ok(Some((toggles, percent)))
}

/// Sets one of computer player `player`'s boxes in an unpacked players chunk, in place; whether
/// the chunk has that computer player.
pub fn set_toggle(chunk: &mut [u8], player: u32, toggle: Toggle, on: bool) -> Result<bool, Error> {
    let Some(computer) = find_player(chunk, player)?.and_then(|p| p.computer) else {
        return Ok(false);
    };
    chunk[index(toggle.at(&computer))] = u8::from(on);
    let (toggles, _) = computer_page(chunk, player)?.expect("still a computer player");
    let place = Toggle::ALL.iter().position(|t| *t == toggle).expect("one of the eight");
    assert_eq!(toggles[place], on, "the flag reads back");
    assert!(index(computer.tuning_at) < chunk.len(), "inside the chunk");
    Ok(true)
}

/// Sets computer player `player`'s share of citizens to `percent` hundredths in an unpacked
/// players chunk, in place, with the flag that the author chose it (`FUN_0043f42e`); whether
/// the chunk has that computer player.
pub fn set_citizen_share(chunk: &mut [u8], player: u32, percent: u32) -> Result<bool, Error> {
    if percent > 100 {
        return Err(Error::Malformed);
    }
    let Some(computer) = find_player(chunk, player)?.and_then(|p| p.computer) else {
        return Ok(false);
    };
    #[allow(clippy::cast_precision_loss, reason = "at most a hundred")]
    let share = percent as f32 * 0.01;
    let at = index(computer.tuning_at + CITIZEN_SHARE_AT);
    chunk[at..at + 4].copy_from_slice(&share.to_le_bytes());
    chunk[index(computer.tuning_at + CITIZEN_SHARE_FLAG_AT)] = 1;
    assert!((0.0..=1.0).contains(&share), "a share");
    assert!(at + 4 < chunk.len(), "inside the chunk");
    Ok(true)
}

/// Gives player `player` the colour of player `source` in an unpacked players chunk, in place
/// (the editor's Set All Players copies the colour button, `SetColor` 0063e222, and the page
/// writes its three parts, `FUN_00526b3a`); whether the chunk has both.
pub fn copy_color(chunk: &mut [u8], player: u32, source: u32) -> Result<bool, Error> {
    let Some(color) = find_player(chunk, source)?.map(|p| p.color) else { return Ok(false) };
    set_color(chunk, player, color)
}

/// Gives player `player` the colour `color` (red, green, blue) in an unpacked players chunk, in
/// place; whether the chunk has the player. A colour that is no number is refused.
pub fn set_color(chunk: &mut [u8], player: u32, color: [f32; 3]) -> Result<bool, Error> {
    if color.iter().any(|part| !part.is_finite()) {
        return Err(Error::Malformed);
    }
    let Some(at) = find_player(chunk, player)?.map(|p| p.color_at) else { return Ok(false) };
    for (part, value) in chunk[index(at)..index(at) + 12].chunks_exact_mut(4).zip(color) {
        part.copy_from_slice(&value.to_le_bytes());
    }
    let again = find_player(chunk, player)?.expect("still there");
    assert_eq!(again.color.map(f32::to_bits), color.map(f32::to_bits), "the colour reads back");
    assert_eq!(again.color_at, at, "nothing moved");
    Ok(true)
}

/// The longest player name [`rename_player`] writes.
pub const NAME_BYTES_MAX: u32 = 255;

/// Renames player `player` in an unpacked players chunk: the chunk with the new name (its
/// length word counting the NUL, the bytes, the NUL) goes into `out`, and its length is
/// returned, or `None` when the chunk has no such player. Nothing in the chunk records sizes
/// or offsets, so the rest moves as it is.
pub fn rename_player(
    chunk: &[u8],
    player: u32,
    name: &[u8],
    out: &mut [u8],
) -> Result<Option<u32>, Error> {
    if name.len() > NAME_BYTES_MAX as usize || name.contains(&0) {
        return Err(Error::Malformed);
    }
    let Some((start, old)) = find_player(chunk, player)?.map(|p| (index(p.name_at), p.name.len()))
    else {
        return Ok(None);
    };
    let stored = u32::from_le_bytes(chunk[start..start + 4].try_into().expect("four bytes"));
    let end = start + 4 + index(stored);
    let length = chunk.len() - (end - start) + 4 + name.len() + 1;
    let target = out.get_mut(..length).ok_or(Error::Malformed)?;
    target[..start].copy_from_slice(&chunk[..start]);
    let count = u32::try_from(name.len() + 1).expect("a short name");
    target[start..start + 4].copy_from_slice(&count.to_le_bytes());
    target[start + 4..start + 4 + name.len()].copy_from_slice(name);
    target[start + 4 + name.len()] = 0;
    target[start + 5 + name.len()..].copy_from_slice(&chunk[end..]);
    assert!(stored as usize >= old, "the stored length covers the old name");
    assert_eq!(length + (end - start), chunk.len() + 4 + name.len() + 1, "only the name changed");
    assert_eq!(find_player(target, player)?.map(|p| p.name), Some(name), "the new name reads back");
    Ok(Some(u32::try_from(length).expect("a chunk's length")))
}

/// The most power codes [`set_civilization`] writes: the civilization manager's list.
pub const POWER_CODES_MAX: u32 = 1295;

/// Gives player `player` a civilization in an unpacked players chunk: its power codes, the two
/// point counters (`+0x34`, `+0x38`) and its name, written at step 15 and again at step 17
/// (`FUN_00521b50`), the two flags and every other byte as they were. The chunk goes into `out`
/// and its length is returned, or `None` when the chunk has no such player.
pub fn set_civilization(
    chunk: &[u8],
    player: u32,
    (name, codes, words): (&[u8], &[u32], (u32, u32)),
    out: &mut [u8],
) -> Result<Option<u32>, Error> {
    if name.len() > NAME_BYTES_MAX as usize || name.contains(&0) {
        return Err(Error::Malformed);
    }
    if codes.len() > index(POWER_CODES_MAX) {
        return Err(Error::Malformed);
    }
    let Some(found) = find_player(chunk, player)? else { return Ok(None) };
    let ((first, first_end), (again, again_end)) =
        (found.civilization_span, found.civilization_again);
    // The flags follow the codes and the two words.
    let flags_at = index(first) + 4 + found.powers.len() + 8;
    assert!(flags_at + 2 < index(first_end), "the flags lie before the name");
    let flags = [chunk[flags_at], chunk[flags_at + 1]];
    let (codes_bytes, name_bytes) = (4 * codes.len(), 4 + name.len() + 1);
    let head = 4 + codes_bytes + 8 + 2 + name_bytes;
    let middle = index(again) - index(first_end);
    let length = index(first) + head + middle + name_bytes + (chunk.len() - index(again_end));
    let target = out.get_mut(..length).ok_or(Error::Malformed)?;
    target[..index(first)].copy_from_slice(&chunk[..index(first)]);
    let mut at = index(first);
    let mut put = |bytes: &[u8]| {
        target[at..at + bytes.len()].copy_from_slice(bytes);
        at += bytes.len();
    };
    put(&u32::try_from(codes.len()).expect("few").to_le_bytes());
    codes.iter().for_each(|c| put(&c.to_le_bytes()));
    put(&words.0.to_le_bytes());
    put(&words.1.to_le_bytes());
    put(&flags);
    put(&u32::try_from(name.len() + 1).expect("a short name").to_le_bytes());
    put(name);
    put(&[0]);
    put(&chunk[index(first_end)..index(again)]);
    put(&u32::try_from(name.len() + 1).expect("a short name").to_le_bytes());
    put(name);
    put(&[0]);
    put(&chunk[index(again_end)..]);
    assert_eq!(at, length, "every byte written");
    let again = find_player(target, player)?.expect("still there");
    assert_eq!(again.civilization, name, "the name reads back");
    assert!(again.power_codes().eq(codes.iter().copied()), "the codes read back");
    Ok(Some(u32::try_from(length).expect("a chunk's length")))
}

/// Removes unit `unit_id` from an unpacked players chunk: its entry becomes an entry with no unit
/// (its class id and a zero byte, as the campaign's own empty entries are), so every count
/// stays as it was; triggers that named it find nothing, as for a dead unit. Writes the
/// shortened chunk into `out` and returns its length, or `None` when no unit has the id.
pub fn remove_unit(chunk: &[u8], unit_id: u32, out: &mut [u8]) -> Result<Option<u32>, Error> {
    let mut found = None;
    read(chunk, &mut |_| {}, &mut |u| {
        if u.unit_id == unit_id && found.is_none() {
            found = Some(u);
        }
    })?;
    let Some(unit) = found else { return Ok(None) };
    let (start, end) = (index(unit.record.0), index(unit.record.1));
    let length = chunk.len() - (end - start) + 5;
    if out.len() < length {
        return Err(Error::OutputSmall);
    }
    out[..start].copy_from_slice(&chunk[..start]);
    out[start..start + 4].copy_from_slice(&unit.class_id.to_le_bytes());
    out[start + 4] = 0;
    out[start + 5..length].copy_from_slice(&chunk[end..]);
    assert_eq!(out[start + 4], 0, "no unit follows");
    assert_eq!(out[..start], chunk[..start], "everything before it kept");
    assert!(end - start >= 5 + 31, "a present unit's entry is longer than an empty one");
    assert!(length < chunk.len(), "the chunk shrinks");
    Ok(Some(u32::try_from(length).expect("under the file limit")))
}

/// The largest tile coordinate [`add_unit`] places a unit on: a map's grid is at most twice
/// [`crate::map::SIDE_MAX`] tiles across.
pub const TILE_MAX: i32 = 2 * crate::map::SIDE_MAX as i32 - 1;

/// What [`add_unit`] wrote: the new chunk's length and the new unit's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Added {
    pub length: u32,
    pub unit_id: u32,
}

/// Adds a unit of class `class_id` for player `owner` on tile `(x, y)` of an unpacked players
/// chunk, written into `out`. Returns `None` when the chunk has no such player.
///
/// The original's editor builds the unit through its class (`EESEAPlaceUnit::Execute`) and the
/// game saves what it built. Without the class factory, the new entry is modelled on a unit of
/// the same class already in the chunk (on the map if one is, then the shortest entry: the idlest
/// unit), so a class nothing in the scenario has is refused as [`Error::Unsupported`]. The copy
/// gets the tile, full health, and for a complex unit the translation moved with the tile. Its id
/// is what `RTSPlayer::AddUnit` gives: the player number in the top byte and the player's
/// serial counter below, which then advances; it goes in bucket `id % 128`, after the bucket's
/// other entries, and the player's unit count grows by one.
pub fn add_unit(
    chunk: &[u8],
    (owner, class_id): (u32, u32),
    (x, y): (i32, i32),
    out: &mut [u8],
) -> Result<Option<Added>, Error> {
    let added = insert_unit((chunk, chunk), (owner, class_id), (x, y), None, out)?;
    assert!(added.is_none_or(|a| a.unit_id >> 24 < PLAYER_COUNT_MAX), "a player's number");
    assert!(added.is_none_or(|a| index(a.length) > chunk.len()), "the chunk grew");
    Ok(added)
}

/// Adds a unit as [`add_unit`] does, but with the id `unit_id` (the owner's number in its top
/// byte, as `RTSPlayer::AddUnit` gives it), for a saved game that writes back a unit play made.
/// The owner's serial counter moves past the id's serial if it was not already. An id the
/// chunk already holds, or whose top byte is not its player's number, is refused.
pub fn add_unit_with_id(
    chunk: &[u8],
    class_id: u32,
    (x, y): (i32, i32),
    unit_id: u32,
    out: &mut [u8],
) -> Result<Option<Added>, Error> {
    let added = insert_unit((chunk, chunk), (unit_id >> 24, class_id), (x, y), Some(unit_id), out)?;
    assert!(added.is_none_or(|a| a.unit_id == unit_id), "the id asked for");
    assert!(added.is_none_or(|a| index(a.length) > chunk.len()), "the chunk grew");
    Ok(added)
}

/// Adds a unit as [`add_unit`] does, but modelled on a unit of the class in another scenario's
/// players chunk, `source`, of the same format: for a test scenario that needs a class its own
/// file lacks (`cargo scenario graft`). The copy keeps whatever else the source's entry holds,
/// as [`add_unit`]'s copy does within one file; the caller checks the two chunks' versions.
pub fn add_unit_from(
    chunk: &[u8],
    source: &[u8],
    (owner, class_id): (u32, u32),
    (x, y): (i32, i32),
    out: &mut [u8],
) -> Result<Option<Added>, Error> {
    let added = insert_unit((chunk, source), (owner, class_id), (x, y), None, out)?;
    assert!(added.is_none_or(|a| a.unit_id >> 24 < PLAYER_COUNT_MAX), "a player's number");
    assert!(added.is_none_or(|a| index(a.length) > chunk.len()), "the chunk grew");
    Ok(added)
}

/// The serials `RTSPlayer::AddUnit` counts modulo: the low 24 bits of an id.
const SERIAL_MASK: u32 = 0x00ff_ffff;

/// [`add_unit`], [`add_unit_with_id`] and [`add_unit_from`]: the template from `source` (the
/// chunk itself but for a graft), the id from the owner's counter when `given` is `None`.
fn insert_unit(
    (chunk, source): (&[u8], &[u8]),
    (owner, class_id): (u32, u32),
    (x, y): (i32, i32),
    given: Option<u32>,
    out: &mut [u8],
) -> Result<Option<Added>, Error> {
    if !(0..=TILE_MAX).contains(&x) || !(0..=TILE_MAX).contains(&y) {
        return Err(Error::Malformed);
    }
    let template = template_of(source, class_id)?.ok_or(Error::Unsupported)?;
    let (start, stop) = (index(template.record.0), index(template.record.1));
    let bytes = template.record.1 - template.record.0;
    assert_eq!(template.class_id, class_id, "a template of the class");
    assert!(stop <= source.len() && bytes >= 37, "a present entry of the source");
    let mut write = |entry: &mut [u8], unit_id: u32| {
        entry.copy_from_slice(&source[start..stop]);
        place(entry, &template, unit_id, (x, y));
    };
    insert_entry(chunk, (owner, class_id), (x, y), given, (bytes, &mut write), out)
}

/// Fills a new entry given the new unit's id.
pub(crate) type EntryWriter<'w> = &'w mut dyn FnMut(&mut [u8], u32);

/// Inserts an entry of `bytes` bytes for a new unit of class `class_id` owned by `owner`, which
/// `write` fills given the new id (from the owner's counter when `given` is `None`), into the
/// bucket its id names, with the counts grown; the chunk with it written into `out`. The entry
/// must read back as a unit of that class on `(x, y)` with full health.
pub(crate) fn insert_entry(
    chunk: &[u8],
    (owner, class_id): (u32, u32),
    (x, y): (i32, i32),
    given: Option<u32>,
    (bytes, write): (u32, EntryWriter<'_>),
    out: &mut [u8],
) -> Result<Option<Added>, Error> {
    if !(37..=1 << 16).contains(&bytes) {
        return Err(Error::Malformed);
    }
    let Some(player) = find_player(chunk, owner)? else { return Ok(None) };
    if player.number >= PLAYER_COUNT_MAX || player.unit_count >= UNIT_COUNT_MAX {
        return Err(Error::Malformed);
    }
    let next = player.next_serial & SERIAL_MASK;
    let (unit_id, serial) = match given {
        None => ((player.number << 24) | next, (next + 1) & SERIAL_MASK),
        Some(id) if id >> 24 == player.number && id & SERIAL_MASK < SERIAL_MASK => {
            (id, next.max((id & SERIAL_MASK) + 1))
        }
        Some(_) => return Err(Error::Malformed),
    };
    assert!(given.is_some() || serial != next, "the counter advances");
    let mut taken = false;
    read(chunk, &mut |_| {}, &mut |u| taken |= u.unit_id == unit_id)?;
    if taken {
        return Err(Error::Malformed);
    }
    let mut probe = Probe { owner, bucket: unit_id % UNIT_BUCKETS, found: None };
    read_probing(chunk, &mut |_| {}, &mut |_| {}, &mut probe)?;
    let (word_at, end) = probe.found.expect("the player was found, so its buckets were");
    assert!(word_at > player.units_at, "the bucket after the unit count");
    assert!(end >= word_at + 4, "the bucket ends after its count");
    let size = index(bytes);
    let length = chunk.len() + size;
    let target = out.get_mut(..length).ok_or(Error::OutputSmall)?;
    let end = index(end);
    target[..end].copy_from_slice(&chunk[..end]);
    target[end + size..].copy_from_slice(&chunk[end..]);
    // The counters all lie before the new entry, so their offsets hold in the output.
    put_word(target, player.serial_at, serial);
    put_word(target, player.units_at, player.unit_count + 1);
    let bucket = u32::from_le_bytes(chunk[index(word_at)..index(word_at) + 4].try_into().unwrap());
    put_word(target, word_at, bucket + 1);
    write(&mut target[end..end + size], unit_id);
    let added = Added { length: u32::try_from(length).map_err(|_| Error::TooLarge)?, unit_id };
    check_added(target, owner, class_id, (x, y), unit_id)?;
    assert!(end >= index(player.units_at + 8), "after the unit count and a bucket's count");
    assert!(length > chunk.len(), "the chunk grows by the entry");
    Ok(Some(added))
}

/// The entry of a new unit by its id: its length, the entry written into the room when given.
pub(crate) type EntryOf<'w> = &'w mut dyn FnMut(u32, Option<&mut [u8]>) -> Result<u32, Error>;

/// Inserts an entry for each of the units `ids` names, every one new to the chunk and all of them
/// in [`bucket_order`], into the bucket its id gives, in one pass over the chunk, with the counts
/// grown and each owner's serial counter moved past its ids. `entry` gives an entry's length
/// when handed no room, and fills the room it asked for. Returns the new length and how many
/// were added: units of a player the chunk lacks are left out.
pub(crate) fn insert_given(
    chunk: &[u8],
    ids: &[u32],
    entry: EntryOf<'_>,
    out: &mut [u8],
) -> Result<(u32, u32), Error> {
    assert!(ids.windows(2).all(|w| bucket_order(w[0]) < bucket_order(w[1])), "in order, once");
    let summary = read(chunk, &mut |_| {}, &mut |_| {})?;
    // How far the chunk is copied, how long the output is, and the next id to file.
    let (mut from, mut to, mut next) = (0usize, 0usize, 0usize);
    for owner in 0..summary.players {
        let first = next;
        while next < ids.len() && ids[next] >> 24 == owner {
            next += 1;
        }
        let mine = &ids[first..next];
        if mine.is_empty() {
            continue;
        }
        let player = find_player(chunk, owner)?.expect("counted by the reader");
        let count = u32::try_from(mine.len()).map_err(|_| Error::TooLarge)?;
        let full = player.unit_count.checked_add(count).is_none_or(|c| c > UNIT_COUNT_MAX);
        if player.number != owner || full {
            return Err(Error::Malformed);
        }
        // Both counters lie before the player's first bucket, so one shift holds for both.
        let start = index(player.units_at);
        let length = start + 4 - from;
        let target = out.get_mut(to..to + length).ok_or(Error::OutputSmall)?;
        target.copy_from_slice(&chunk[from..start + 4]);
        let units_at = to + start - from;
        (from, to) = (start + 4, to + length);
        let mut serial = player.next_serial & SERIAL_MASK;
        let mut filed = 0usize;
        let mut walk = Cursor { bytes: chunk, offset: player.units_at + 4 };
        for bucket in 0..UNIT_BUCKETS {
            let held = walk.u32()?;
            for _ in 0..held {
                unit(&mut walk, owner, &mut |_| {}, &mut Summary::default())?;
            }
            let end = index(walk.offset);
            let target = out.get_mut(to..to + end - from).ok_or(Error::OutputSmall)?;
            target.copy_from_slice(&chunk[from..end]);
            let count_at = to;
            (from, to) = (end, to + end - from);
            let before = filed;
            while filed < mine.len() && mine[filed] % UNIT_BUCKETS == bucket {
                let id = mine[filed];
                let bytes = index(entry(id, None)?);
                let room = out.get_mut(to..to + bytes).ok_or(Error::OutputSmall)?;
                entry(id, Some(room))?;
                serial = serial.max((id & SERIAL_MASK) + 1);
                (to, filed) = (to + bytes, filed + 1);
            }
            let added = u32::try_from(filed - before).expect("under UNIT_COUNT_MAX");
            put_word(out, u32::try_from(count_at).map_err(|_| Error::TooLarge)?, held + added);
        }
        assert_eq!(filed, mine.len(), "every bucket was met");
        let units_at = u32::try_from(units_at).map_err(|_| Error::TooLarge)?;
        put_word(out, units_at, player.unit_count + count);
        put_word(out, units_at - (player.units_at - player.serial_at), serial & SERIAL_MASK);
    }
    let rest = &chunk[from..];
    out.get_mut(to..to + rest.len()).ok_or(Error::OutputSmall)?.copy_from_slice(rest);
    let length = to + rest.len();
    let added = u32::try_from(next).map_err(|_| Error::TooLarge)?;
    let again = read(&out[..length], &mut |_| {}, &mut |_| {})?;
    let units = |s: &Summary| s.simple_units + s.complex_units;
    assert_eq!(units(&again), units(&summary) + added, "each new unit reads back");
    assert_eq!(again.players, summary.players, "the same players");
    Ok((u32::try_from(length).map_err(|_| Error::TooLarge)?, added))
}

/// Where a unit's entry lies among a chunk's new ones: by owner, by bucket, then by id.
pub fn bucket_order(id: u32) -> (u32, u32, u32) {
    let order = (id >> 24, id % UNIT_BUCKETS, id);
    assert!(order.1 < UNIT_BUCKETS, "a bucket");
    assert_eq!(order.0, id >> 24, "the owner's number leads");
    order
}

/// How long each of many new entries is, and what fills it given its place among them and its id.
pub(crate) type EntriesWriter<'w> =
    (&'w dyn Fn(u32) -> Result<u32, Error>, &'w mut dyn FnMut(u32, &mut [u8], u32));

/// [`insert_entry`] for `count` new units of `owner` at once, with the ids its counter gives in
/// order: each bucket is copied with its new entries after its old ones. Returns the new length
/// and the first id.
pub(crate) fn insert_entries(
    chunk: &[u8],
    (owner, count): (u32, u32),
    (size, write): EntriesWriter<'_>,
    out: &mut [u8],
) -> Result<Option<Added>, Error> {
    let Some(player) = find_player(chunk, owner)? else { return Ok(None) };
    let first = player.next_serial & SERIAL_MASK;
    let full = player.unit_count.checked_add(count).is_none_or(|c| c > UNIT_COUNT_MAX);
    if player.number >= PLAYER_COUNT_MAX || full || first + count >= SERIAL_MASK {
        return Err(Error::Malformed);
    }
    let first_id = (player.number << 24) | first;
    let new = first_id..first_id + count;
    let mut taken = false;
    read(chunk, &mut |_| {}, &mut |u| taken |= new.contains(&u.unit_id))?;
    if taken {
        return Err(Error::Malformed);
    }
    let (mut from, mut to) = (0usize, 0usize);
    for bucket in 0..UNIT_BUCKETS {
        let mut probe = Probe { owner, bucket, found: None };
        read_probing(chunk, &mut |_| {}, &mut |_| {}, &mut probe)?;
        let (word_at, end) = probe.found.expect("the player was found, so its buckets were");
        let (word_at, end) = (index(word_at), index(end));
        assert!(from <= word_at && word_at + 4 <= end, "the buckets in their order");
        let length = end - from;
        out.get_mut(to..to + length).ok_or(Error::OutputSmall)?.copy_from_slice(&chunk[from..end]);
        let counted = u32::try_from(to + word_at - from).map_err(|_| Error::TooLarge)?;
        (from, to) = (end, to + length);
        let mut at = (bucket + UNIT_BUCKETS - first_id % UNIT_BUCKETS) % UNIT_BUCKETS;
        let mut held = u32::from_le_bytes(chunk[word_at..word_at + 4].try_into().unwrap());
        while at < count {
            let bytes = index(size(at)?);
            write(at, out.get_mut(to..to + bytes).ok_or(Error::OutputSmall)?, first_id + at);
            (to, held, at) = (to + bytes, held + 1, at + UNIT_BUCKETS);
        }
        put_word(out, counted, held);
    }
    let rest = &chunk[from..];
    out.get_mut(to..to + rest.len()).ok_or(Error::OutputSmall)?.copy_from_slice(rest);
    let length = to + rest.len();
    // Both counters lie before the player's first bucket, so their offsets hold.
    put_word(out, player.serial_at, first + count);
    put_word(out, player.units_at, player.unit_count + count);
    let mut seen = 0u32;
    read(&out[..length], &mut |_| {}, &mut |u| {
        seen += u32::from(u.owner == owner && new.contains(&u.unit_id));
    })?;
    assert_eq!(seen, count, "each new unit reads back once");
    assert!(length > chunk.len(), "the chunk grows by the entries");
    let length = u32::try_from(length).map_err(|_| Error::TooLarge)?;
    Ok(Some(Added { length, unit_id: first_id }))
}

/// The unit of class `class_id` a new one is modelled on: on the map if any is, then the one
/// with the shortest entry, the first of equals.
fn template_of(chunk: &[u8], class_id: u32) -> Result<Option<Unit>, Error> {
    let mut best: Option<Unit> = None;
    let rank = |u: &Unit| (u.tile_x == OFF_MAP || u.tile_y == OFF_MAP, u.record.1 - u.record.0);
    read(chunk, &mut |_| {}, &mut |u| {
        if u.class_id == class_id && best.is_none_or(|b| rank(&u) < rank(&b)) {
            best = Some(u);
        }
    })?;
    assert!(best.is_none_or(|b| b.class_id == class_id), "a unit of the class");
    assert!(best.is_none_or(|b| b.record.1 - b.record.0 >= 37), "a present unit's entry");
    Ok(best)
}

/// Writes a little-endian word at `at`.
pub(crate) fn put_word(bytes: &mut [u8], at: u32, value: u32) {
    let at = index(at);
    assert!(at + 4 <= bytes.len(), "the word is inside the bytes");
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    assert_eq!(bytes[at..at + 4], value.to_le_bytes(), "written");
}

/// Turns a copy of `template`'s entry into the new unit's: its tile, id, full health and, for a
/// complex unit, its translation (the template's offset within its tile kept, or the tile's
/// centre when the template stands off the map).
fn place(entry: &mut [u8], template: &Unit, unit_id: u32, (x, y): (i32, i32)) {
    let tile = template.tile_at - template.record.0;
    put_word(entry, tile, u32::from_le_bytes(x.to_le_bytes()));
    put_word(entry, tile + 4, u32::from_le_bytes(y.to_le_bytes()));
    put_word(entry, tile + 8, unit_id);
    // After the tile and id, three flag bytes and a state word, then the hit-point ratio.
    put_word(entry, tile + 12 + 3 + 4, 1.0f32.to_bits());
    if let (Some(position_at), Some(transform)) = (template.position_at, template.transform) {
        let off = template.tile_x == OFF_MAP || template.tile_y == OFF_MAP;
        #[allow(clippy::cast_precision_loss, reason = "tiles are far below 2^24")]
        let within = |translation: f32, tile: i32| {
            if off { 0.5 } else { (translation - tile as f32).clamp(0.0, 1.0) }
        };
        let fraction =
            [within(transform[3], template.tile_x), within(transform[7], template.tile_y)];
        // The transformation follows the 12 position bytes; x and y translate at 3 and 7.
        let translation = position_at - template.record.0 + 12;
        #[allow(clippy::cast_precision_loss, reason = "tiles are far below 2^24")]
        for (slot, value) in [(3, x as f32 + fraction[0]), (7, y as f32 + fraction[1])] {
            put_word(entry, translation + slot * 4, value.to_bits());
        }
    }
    let id_at = index(tile + 8);
    assert_eq!(entry[id_at..id_at + 4], unit_id.to_le_bytes(), "the new id");
    assert!(template.complex == template.position_at.is_some(), "complex units have a position");
    assert_eq!(entry[index(tile)..index(tile) + 4], x.to_le_bytes(), "the new tile");
}

/// Reads the chunk with the new unit back: it must be there once, as asked.
fn check_added(
    chunk: &[u8],
    owner: u32,
    class_id: u32,
    (x, y): (i32, i32),
    unit_id: u32,
) -> Result<(), Error> {
    let mut seen = 0u32;
    read(chunk, &mut |_| {}, &mut |u| {
        if u.unit_id == unit_id {
            assert_eq!((u.owner, u.class_id), (owner, class_id), "the owner and class asked");
            assert_eq!((u.tile_x, u.tile_y, u.hit_points), (x, y, 1.0), "where asked, whole");
            seen += 1;
        }
    })?;
    assert_eq!(seen, 1, "the new unit reads back once");
    assert_eq!(unit_id % UNIT_BUCKETS, unit_id & 0x7f, "a bucket by the id's low bits");
    Ok(())
}

/// What [`complex_unit`] reports: the transformation, where the position is, the position, and
/// the animation state.
struct Complex {
    transform: [f32; 16],
    position_at: u32,
    position: [f32; 3],
    animation: Animation,
    /// The front of goal queue 0, and the goals in every queue.
    goals: (Option<Goal>, u32),
    links: Links,
    /// The items waiting in the production queue and the item in production.
    production: (u32, Option<u32>),
    /// The mana ratio (`+0x2d0`) and the mana countdown (`+0x2cc`).
    mana: (f32, i32),
    /// The raised and lowered morale counters (`+0x2c4`, `+0x2c8`).
    morale: (i32, i32),
    /// The first of step 12's two bytes (`+0x343`).
    copied: bool,
    /// The construction finished byte (`+0x340`) and where it lies.
    finished: (bool, u32),
    /// The id of its action.
    action: u32,
}

/// The word `+0x25c` holds when nothing is in production (`FUN_005f077c(100000)`).
const NOTHING_PRODUCED: u32 = 100_000;

/// `EEComplexUnit::Restore` after `EEUnit::Restore`, the steps numbered as in the note.
fn complex_unit(cursor: &mut Cursor<'_>) -> Result<Complex, Error> {
    let before = cursor.offset;
    // 1: three lists of words: the production queue's tech ids (`+0x4c`, the first list
    // `EEComplexUnit::Save` 005e6c29 writes), another, and the occupant list (`+0x6c`, read
    // from the disassembly at 005e511d). 2: waypoints, a point and two floats each.
    let waiting = skip_signed_list(cursor, 4)?;
    skip_signed_list(cursor, 4)?;
    let mut links = Links { occupants_at: cursor.offset + 4, ..Links::default() };
    links.occupant_count = skip_signed_list(cursor, 4)?;
    skip_signed_list(cursor, 12 + 4 + 4)?;
    // 3: position, transformation, high mode (`+0x342`), scale, frame (`+0x178`), orientations
    // and class-related words.
    let position_at = cursor.offset;
    let position = [cursor.f32()?, cursor.f32()?, cursor.f32()?];
    let mut transform = [0.0f32; 16];
    for value in &mut transform {
        *value = cursor.f32()?;
    }
    assert_eq!(cursor.offset - position_at, 12 + 64, "a position and 16 floats");
    let high = cursor.u8()? != 0;
    let scale_bits = cursor.u32()?;
    let frame = cursor.u32()?;
    // Two orientations, two words, `+0x1c0`, `+0x1c4`, `+0x1cc..+0x1d4`, the holder `+0x1d8`
    // (`FUN_005e191d`'s fourth word of the four), and the action's id.
    skip(cursor, 12 + 12 + 8 + 4 + 4)?;
    links.container = cursor.u32()?;
    links.next = cursor.u32()?;
    skip(cursor, 4)?;
    links.holder = cursor.u32()?;
    let action = cursor.u32()?;
    // 4: a list of floats.
    skip_signed_list(cursor, 4)?;
    // 5: 120 bytes, the animation (`+0x260`) at 20 and the carried milliseconds (`+0x2fc`) at
    // 104; 6: 31 bytes, the hold flag (`+0x337`) at 9; 7 and 8: 21 and 35 bytes, step 7 the
    // last attacker `+0x1dc` and the reference `+0x1e0` first.
    links.room_at = cursor.offset + 64;
    let (current, index, (carried_milliseconds, rot_milliseconds), (held, finished)) =
        animation_words(cursor)?;
    // The finished byte is the 14th of step 6, which ends 31 bytes after it begins.
    let finished = (finished, cursor.offset - 31 + 13);
    let producing = (current != NOTHING_PRODUCED).then_some(current);
    skip(cursor, 4)?;
    links.reference = cursor.u32()?;
    skip(cursor, 21 - 8 + 35)?;
    // 9: goal queues (`LoadGoalQueues_005f5bad` each), queue 0 the one the unit pursues.
    let queues = count(cursor)?;
    let (mut current, mut total) = (None, 0u32);
    for queue in 0..queues {
        let goals = count(cursor)?;
        for position in 0..goals {
            let read = goal(cursor)?;
            if (queue, position) == (0, 0) {
                current = Some(read);
            }
        }
        total = total.checked_add(goals).ok_or(Error::Malformed)?;
        skip(cursor, 4 + 4 + 1)?;
    }
    // 10 to 13: counters, a list, 75 bytes of state, a list, then 24 bytes. Of the 75: a
    // float, two bytes, four words, a flag byte, a point of two words, the morale counters
    // (`+0x2c4`, `+0x2c8`; 39 bytes), then the mana ratio (`+0x2d0`) and its countdown
    // (`+0x2cc`).
    skip(cursor, 16)?;
    skip_signed_list(cursor, 4)?;
    skip(cursor, 4)?;
    let copied = cursor.u8()? != 0;
    skip(cursor, 1 + 16 + 1 + 8)?;
    let morale = (cursor.i32()?, cursor.i32()?);
    let mana = (cursor.f32()?, cursor.i32()?);
    skip(cursor, 75 - 39 - 8)?;
    skip_signed_list(cursor, 4)?;
    skip(cursor, 24)?;
    assert!(queues <= LIST_COUNT_MAX);
    assert!(cursor.offset - before >= 145 + 207 + 4 + 16 + 75 + 24, "the fixed parts were read");
    assert!(current.is_none() || total > 0, "a current goal is counted");
    let animation =
        Animation { index, frame, carried_milliseconds, held, high, rot_milliseconds, scale_bits };
    assert!(links.occupants_at > before, "the occupant list lies inside the record");
    assert!(waiting <= LIST_COUNT_MAX, "a bounded queue");
    let production = (waiting, producing);
    let goals = (current, total);
    Ok(Complex {
        transform,
        position_at,
        position,
        animation,
        goals,
        links,
        production,
        mana,
        morale,
        copied,
        finished,
        action,
    })
}

/// What [`animation_words`] reads.
type AnimationWords = (u32, u32, (u32, u32), (bool, bool));

/// Steps 5 and 6 of `EEComplexUnit::Restore` (151 bytes), reading the item in production
/// (`+0x25c`), the animation index, the carried milliseconds with the rot timer (`+0x2a8`,
/// read at 68 after `+0x2a0` and `+0x2a4`) and the hold flag from them.
fn animation_words(cursor: &mut Cursor<'_>) -> Result<AnimationWords, Error> {
    let start = cursor.offset;
    skip(cursor, 4 * 4)?;
    let producing = cursor.u32()?;
    let index = cursor.u32()?;
    skip(cursor, 68 - 24)?;
    let rot = cursor.u32()?;
    skip(cursor, 104 - 72)?;
    let carried = cursor.u32()?;
    skip(cursor, 120 - 108 + 4 + 2 + 3)?;
    let held = cursor.u8()? != 0;
    // `+0x33f`, `+0x33e`, `+0x336`, then the finished byte `+0x340`.
    skip(cursor, 3)?;
    let finished = cursor.u8()? != 0;
    skip(cursor, 31 - 14)?;
    assert_eq!(cursor.offset - start, 120 + 31, "steps 5 and 6 whole");
    assert!(start < cursor.offset, "read forward");
    Ok((producing, index, (carried, rot), (held, finished)))
}

/// A unit goal: a type byte, then its class's `Restore`: `EEUnitGoal::Restore` (006285c3, 18
/// bytes in the current format) and the type's own fields, except type 15, whose `Restore`
/// reads only its own. Types 5, 13, 14 and any other make no goal in the original, which then
/// calls through a null object; they are refused.
fn goal(cursor: &mut Cursor<'_>) -> Result<Goal, Error> {
    let before = cursor.offset;
    let kind = cursor.u8()?;
    if kind != 15 {
        skip(cursor, GOAL_BASE_BYTES)?;
    }
    let goal = match kind {
        // A point, a flag, a float and three flags.
        1 => {
            let point = point3(cursor)?;
            skip(cursor, 1 + 4 + 3)?;
            Goal::Location { point }
        }
        // `+0x30`, `+0x2c`, then the target's tile.
        2 => {
            let (target, group) = (cursor.u32()?, cursor.u32()?);
            skip(cursor, POINT2_BYTES)?;
            Goal::AttackUnit { target, group }
        }
        3 => Goal::AttackGround { point: point3(cursor)? },
        // The building, two flags, a word and a flag.
        4 => {
            let target = cursor.u32()?;
            skip(cursor, 1 + 1 + 4 + 1)?;
            Goal::BuildRepair { target }
        }
        // Two objects, a flag, a point, a flag and a point.
        6 => {
            let (target, site) = (cursor.u32()?, cursor.u32()?);
            skip(cursor, 1 + POINT3_BYTES + 1 + POINT3_BYTES)?;
            Goal::Gather { target, site }
        }
        7 => {
            let (container, passengers) = container_goal(cursor)?;
            Goal::LoadTransport { container, passengers }
        }
        // The transport, the tile, then two points (from format 0.0xdb).
        8 => {
            let transport = cursor.u32()?;
            let tile = (cursor.i32()?, cursor.i32()?);
            skip(cursor, POINT2_BYTES + POINT2_BYTES)?;
            Goal::UnloadTransport { transport, tile }
        }
        9 => {
            let (first, second) = (cursor.u32()?, cursor.u32()?);
            skip(cursor, 1)?;
            Goal::Patrol { first, second }
        }
        10 => explore_goal(cursor)?,
        11 => {
            let (unit, object) = (cursor.u32()?, cursor.u32()?);
            let words = [cursor.i32()?, cursor.i32()?, cursor.i32()?];
            Goal::CastCalamity { unit, object, words }
        }
        // The container goal, then two words and a flag.
        12 => {
            let (container, passengers) = container_goal(cursor)?;
            skip(cursor, 4 + 4 + 1)?;
            Goal::LoadGarrison { container, passengers }
        }
        // No base: a flag, then the unit and a word when it is set.
        15 => {
            let target = if cursor.u8()? != 0 {
                let target = cursor.u32()?;
                skip(cursor, 4)?;
                Some(target)
            } else {
                None
            };
            Goal::HealUnit { target }
        }
        _ => return Err(Error::Unsupported),
    };
    assert!(cursor.offset - before >= 2, "a type and some fields");
    // The shortest own fields are the patrol's nine bytes.
    assert!(kind == 15 || cursor.offset - before >= 1 + GOAL_BASE_BYTES + 9);
    Ok(goal)
}

/// A `GE3DPoint`.
fn point3(cursor: &mut Cursor<'_>) -> Result<[f32; 3], Error> {
    let before = cursor.offset;
    let point = [cursor.f32()?, cursor.f32()?, cursor.f32()?];
    assert_eq!(cursor.offset - before, POINT3_BYTES);
    assert_eq!(point.len(), 3, "x, y and height");
    Ok(point)
}

/// `LoadContainerGoal_0061382c` after the base, in the current format (from 0.0xdd): the
/// container, the passengers' ids, a float, a point and two tile points. Returns the container
/// and the number of passengers.
fn container_goal(cursor: &mut Cursor<'_>) -> Result<(u32, u32), Error> {
    let before = cursor.offset;
    let container = cursor.u32()?;
    let passengers = skip_list(cursor, 4)?;
    skip(cursor, 4 + POINT3_BYTES + POINT2_BYTES + POINT2_BYTES)?;
    assert_eq!(cursor.offset - before, 4 + 4 + passengers * 4 + 4 + 12 + 16);
    assert!(passengers <= LIST_COUNT_MAX);
    Ok((container, passengers))
}

/// `EEUGExplore::Restore` after the base: the tiles to explore, a tile, two flags and a word.
fn explore_goal(cursor: &mut Cursor<'_>) -> Result<Goal, Error> {
    let before = cursor.offset;
    let points = skip_list(cursor, POINT2_BYTES)?;
    skip(cursor, POINT2_BYTES + 1 + 1 + 4)?;
    assert_eq!(cursor.offset - before, 4 + points * POINT2_BYTES + 14);
    assert!(points <= LIST_COUNT_MAX);
    Ok(Goal::Explore { points })
}

/// What `EEPlayer::Load` holds after the units that is reported.
struct Economy<'a> {
    epoch: Option<u32>,
    starting_epoch: Option<u32>,
    tree: Option<Tree>,
    /// The tech tree's list: per tech an id and three flags (`notes/economy.md` 4.6).
    techs: &'a [u8],
    stockpile: [i32; 7],
    diplomacy: [u32; 17],
    chat_custom: u32,
    stockpile_at: u32,
    diplomacy_at: u32,
    epoch_at: Option<u32>,
    techs_at: u32,
}

/// Steps 5 to 11 of `EEPlayer::Load`: the goal-id counter, the tech tree, the stockpile,
/// groups, statistics, two counters and the diplomacy table.
fn economy<'a>(cursor: &mut Cursor<'a>) -> Result<Economy<'a>, Error> {
    let before = cursor.offset;
    skip(cursor, 4)?;
    let mut stored = Tree::default();
    let ((epoch, starting_epoch), (techs, techs_at), epoch_at) = if cursor.u8()? != 0 {
        tech_tree(cursor, &mut stored).map(|((e, s), t, at)| ((Some(e), Some(s)), t, Some(at)))?
    } else {
        ((None, None), (&[][..], cursor.offset), None)
    };
    let tree = epoch.map(|_| stored);
    assert!(tree.is_some() || stored == Tree::default(), "no tree, nothing stored");
    skip(cursor, 4)?;
    if cursor.u32()? != STOCKPILE_SLOTS {
        return Err(Error::Unsupported);
    }
    let stockpile_at = cursor.offset;
    let mut stockpile = [0; 7];
    for slot in &mut stockpile {
        *slot = cursor.i32()?;
    }
    let groups = count(cursor)?;
    for _ in 0..groups {
        skip(cursor, 4)?;
        skip_list(cursor, 4)?;
        skip(cursor, 1)?;
    }
    statistics(cursor)?;
    skip(cursor, 4 + 4)?;
    let diplomacy_at = cursor.offset;
    let mut diplomacy = [0; 17];
    let mut chat_custom = 0u32;
    for (slot, stance) in (0u32..).zip(&mut diplomacy) {
        *stance = cursor.u32()?;
        if cursor.u8()? != 0 {
            chat_custom |= 1 << slot;
        }
    }
    assert!(chat_custom >> DIPLOMACY_SLOTS == 0, "a bit per slot");
    const _: () = assert!(STOCKPILE_SLOTS == 7 && DIPLOMACY_SLOTS == 17, "the arrays' lengths");
    assert!(groups <= LIST_COUNT_MAX);
    assert!(cursor.offset - before >= 4 + 1 + 4 + 4 + 4 * 7 + 4 + 12 + 8 + 5 * 17);
    assert!(diplomacy_at > stockpile_at, "the diplomacy table after the stockpile");
    assert!(stockpile_at > before, "the stockpile inside the economy block");
    assert_eq!(epoch.is_some(), starting_epoch.is_some(), "both epochs or neither");
    assert_eq!(epoch.is_some(), epoch_at.is_some(), "an epoch has a place");
    assert_eq!(epoch.is_some(), tree.is_some(), "a tree's state with its epochs");
    Ok(Economy {
        epoch,
        starting_epoch,
        tree,
        techs,
        stockpile,
        diplomacy,
        chat_custom,
        stockpile_at,
        diplomacy_at,
        epoch_at,
        techs_at,
    })
}

/// The tech tree (`FUN_005bc1f2`); returns the current and starting epochs, the list's bytes
/// with where they start, and where the current epoch is, and fills `stored` with the rest.
#[allow(clippy::type_complexity, reason = "two epochs, a list and two offsets")]
fn tech_tree<'a>(
    cursor: &mut Cursor<'a>,
    stored: &mut Tree,
) -> Result<((u32, u32), (&'a [u8], u32), u32), Error> {
    if cursor.u32()? > EPOCH_SLOTS {
        return Err(Error::Malformed);
    }
    stored.wonder_gap = cursor.i32()?;
    // Each tech: an id and three flags.
    let techs = count(cursor)?;
    let list_at = cursor.offset;
    let list = cursor.take(techs * TECH_BYTES)?;
    let epoch_at = cursor.offset;
    let epoch = cursor.u32()?;
    let starting_epoch = cursor.u32()?;
    // The highest epoch, then one word per epoch slot, whatever the count says
    // (`EETechTreeEpoch::LoadAdvanceCounter` 005bda10, once for each of the 14 nodes).
    stored.highest_epoch = cursor.u32()?;
    for counter in &mut stored.advance_counters {
        *counter = cursor.u32()?;
    }
    assert!(techs <= LIST_COUNT_MAX);
    assert_eq!(list.len() as u64, u64::from(techs) * u64::from(TECH_BYTES), "whole entries");
    assert!(cursor.offset >= 4 + 4 + 4 + 4 * 3 + 4 * EPOCH_SLOTS);
    assert!(epoch_at >= 12, "after the tree's header");
    assert_eq!(cursor.offset - epoch_at, 4 * 3 + 4 * EPOCH_SLOTS, "three epochs and the slots");
    assert_eq!(epoch_at - list_at, techs * TECH_BYTES, "the epochs follow the list");
    assert!(list_at >= 8, "the list after the count and the wonder gap");
    Ok(((epoch, starting_epoch), (list, list_at), epoch_at))
}

/// `EEPlayerStatistics`: a name, a word, then rows of a word, a flag and pairs.
fn statistics(cursor: &mut Cursor<'_>) -> Result<(), Error> {
    let before = cursor.offset;
    cursor.string()?;
    skip(cursor, 4)?;
    let rows = count(cursor)?;
    for _ in 0..rows {
        skip(cursor, 4 + 1)?;
        skip_list(cursor, 4 + 4)?;
    }
    assert!(rows <= LIST_COUNT_MAX);
    assert!(cursor.offset - before >= 4 + 4 + 4 + rows * 9);
    Ok(())
}

/// What `relations` finds: the civilization's name and codes, shared sight, and the spans.
type Relations<'a> = (&'a [u8], &'a [u8], (bool, u32), ((u32, u32), (u32, u32)));

/// Steps 12 to 17: air traffic, the selected group, flags, the civilization, the saved groups
/// and the civilization's name again. Returns the civilization's name, its power codes'
/// bytes, and the shared line-of-sight flag with its place.
fn relations<'a>(cursor: &mut Cursor<'a>) -> Result<Relations<'a>, Error> {
    let controls = count(cursor)?;
    for _ in 0..controls {
        let keys = count(cursor)?;
        for _ in 0..keys {
            skip(cursor, 4)?;
            skip_list(cursor, 4 + 4)?;
        }
        skip(cursor, 4 + 4)?;
    }
    skip(cursor, 4)?;
    skip_list(cursor, 4)?;
    // The selected group's last word; then `+0xa28`, a word, the shared line-of-sight flag
    // (`+0xb3f`) and `+0x9e0`.
    skip(cursor, 4 + 4 + 4)?;
    let shared_sight_at = cursor.offset;
    let shared_sight = cursor.u8()? != 0;
    skip(cursor, 4)?;
    // The civilization (FUN_00521b50): its power codes, two words, two flags, its name.
    let first = cursor.offset;
    let powers = count(cursor)?;
    let codes = cursor.take(powers * 4)?;
    skip(cursor, 4 + 4 + 1 + 1)?;
    let civilization = cursor.string()?;
    let first_end = cursor.offset;
    for _ in 0..SAVED_GROUPS {
        skip(cursor, 4)?;
        skip_list(cursor, 4)?;
    }
    let again = cursor.offset;
    cursor.string()?;
    let spans = ((first, first_end), (again, cursor.offset));
    assert!(first < first_end && first_end <= again && again < cursor.offset, "in order");
    assert!(controls <= LIST_COUNT_MAX);
    assert!(civilization.len() <= index(crate::STRING_BYTES_MAX));
    assert_eq!(codes.len() % 4, 0, "whole codes");
    Ok((civilization, codes, (shared_sight, shared_sight_at), spans))
}

/// Steps 18 to 26: queued improvements, objectives, a table, events and the closing lists.
fn queues(cursor: &mut Cursor<'_>) -> Result<(), Error> {
    let improvements = count(cursor)?;
    for _ in 0..improvements {
        skip(cursor, 4 + 4)?;
        skip_list(cursor, 4)?;
    }
    skip_list(cursor, 4)?;
    let objects = count(cursor)?;
    for _ in 0..objects {
        skip(cursor, 97)?;
        skip_list(cursor, 4)?;
        skip(cursor, 12)?;
    }
    let (rows, columns) = (count(cursor)?, count(cursor)?);
    let table_bytes = rows.checked_mul(columns).and_then(|cells| cells.checked_mul(4));
    cursor.take(table_bytes.ok_or(Error::Truncated)?)?;
    skip(cursor, 4)?;
    // Events: three words, a float, a flag and three words.
    skip_list(cursor, 12 + 4 + 1 + 12)?;
    skip(cursor, 4 + 4 + 4)?;
    skip_list(cursor, 4 + 8 + 4 + 4)?;
    skip_list(cursor, 4)?;
    assert!(improvements <= LIST_COUNT_MAX && objects <= LIST_COUNT_MAX);
    assert!(rows <= LIST_COUNT_MAX && columns <= LIST_COUNT_MAX);
    Ok(())
}

/// The computer player's combat manager: personnel, attack groups, military aid and state.
fn combat_manager(cursor: &mut Cursor<'_>) -> Result<(u32, u32), Error> {
    skip_list(cursor, 4 + 4)?;
    let requests = count(cursor)?;
    for _ in 0..requests {
        skip(cursor, 4)?;
        skip_list(cursor, 4 + 4 + 4 + 1)?;
        skip(cursor, 30)?;
    }
    skip(cursor, 4)?;
    // The personnel pool (`EECPPersonnel::Load` 00482d0a): the units the AI may take into
    // attack groups, by id.
    let personnel_at = cursor.offset + 4;
    let personnel = skip_list(cursor, 4)?;
    let groups = count(cursor)?;
    for _ in 0..groups {
        attack_group(cursor)?;
    }
    skip(cursor, 4)?;
    military_aid(cursor)?;
    skip(cursor, 4 + 4 + 1 + 1)?;
    // The tasks a scenario listed for the player, and those at hostile targets.
    skip_signed_list(cursor, AG_TASK_BYTES)?;
    skip_signed_list(cursor, AG_TASK_BYTES)?;
    skip(cursor, 1)?;
    skip_signed_list(cursor, 4)?;
    skip_signed_list(cursor, 12)?;
    assert!(requests <= LIST_COUNT_MAX);
    assert!(groups <= LIST_COUNT_MAX);
    assert!(personnel <= LIST_COUNT_MAX);
    Ok((personnel_at, personnel))
}

/// The bytes of an attack group's base record (`FUN_0047c5f9`), task and order.
const AG_BASE_BYTES: u32 = 20;
const AG_TASK_BYTES: u32 = AG_BASE_BYTES + 22;
const AG_ORDER_BYTES: u32 = AG_BASE_BYTES + 29;
/// `EECPAttackSubGroupUnit::Load`: a base, four words, three flags, a word, four floats and
/// three words.
const SUBGROUP_UNIT_BYTES: u32 = AG_BASE_BYTES + 16 + 3 + 4 + 16 + 12;

/// `EECPAttackGroup`: a task, sub-groups each led by its kind, orders and a tail.
fn attack_group(cursor: &mut Cursor<'_>) -> Result<(), Error> {
    skip(cursor, AG_TASK_BYTES)?;
    let subgroups = count(cursor)?;
    for _ in 0..subgroups {
        let kind = cursor.i32()?;
        attack_subgroup(cursor, kind)?;
    }
    let orders = skip_list(cursor, AG_ORDER_BYTES)?;
    skip(cursor, 4 + 2 + 1)?;
    assert!(subgroups <= LIST_COUNT_MAX);
    assert!(orders <= LIST_COUNT_MAX);
    Ok(())
}

/// `EECPAttackSubGroup::Load`, and for land kinds (0, 5, 8 and above) `EECPASGLand::Load`.
/// Sea and air kinds add nothing; the transports (3 sea, 4 air) add `EECPASGTransport::Load`
/// (00450bf5): the carried land sub-group's id and a word. Negative kinds are rejected.
fn attack_subgroup(cursor: &mut Cursor<'_>, kind: i32) -> Result<(), Error> {
    let (land, transport) = match kind {
        0 | 5 | 8.. => (true, false),
        1 | 2 | 6 | 7 => (false, false),
        3 | 4 => (false, true),
        _ => return Err(Error::Unsupported),
    };
    // The members: each a kind (`CreateAttackSubGroupUnit_00455442`) and
    // `EECPAttackSubGroupUnit::Load` (00463d6d), which no subclass overrides.
    let members = count(cursor)?;
    for _ in 0..members {
        skip(cursor, 4 + SUBGROUP_UNIT_BYTES)?;
    }
    skip_list(cursor, 12)?;
    // A rectangle, two bases, a task, then 68 bytes of state.
    skip(cursor, 16 + AG_BASE_BYTES * 2 + AG_TASK_BYTES + 68)?;
    if land {
        skip(cursor, AG_BASE_BYTES * 2 + 25)?;
        skip_list(cursor, 12)?;
    }
    if transport {
        skip(cursor, 4 + 4)?;
    }
    assert!(kind >= 0);
    assert!(members <= LIST_COUNT_MAX, "a bounded list");
    Ok(())
}

/// Military aid (`FUN_0047648f`): a word, a flag, optional packages, then a tail.
fn military_aid(cursor: &mut Cursor<'_>) -> Result<(), Error> {
    skip(cursor, 4 + 1)?;
    let packages = count(cursor)?;
    let mut present: u32 = 0;
    for _ in 0..packages {
        if cursor.u8()? != 0 {
            skip_list(cursor, 4)?;
            skip(cursor, 36)?;
            present += 1;
        }
    }
    skip(cursor, 4)?;
    skip_list(cursor, 4)?;
    skip(cursor, 4)?;
    assert!(present <= packages);
    assert!(packages <= LIST_COUNT_MAX);
    Ok(())
}

/// The civilization manager (`FUN_0046d4a7`), each helper's lists in turn.
fn civilization_manager(cursor: &mut Cursor<'_>) -> Result<(), Error> {
    let before = cursor.offset;
    // FUN_0048c5b2.
    skip_lists(cursor, 7, 4)?;
    skip(cursor, 28 + 28 + 9 + 16)?;
    // FUN_00467d18.
    skip_lists(cursor, EPOCH_SLOTS, 12)?;
    skip(cursor, 12)?;
    // FUN_00485d95.
    skip_list(cursor, 4)?;
    skip_lists(cursor, EPOCH_SLOTS, 4)?;
    skip(cursor, 9)?;
    // FUN_0048f8d6.
    skip_lists(cursor, EPOCH_SLOTS, 14)?;
    skip_list(cursor, 8)?;
    skip(cursor, 5)?;
    skip(cursor, 28)?;
    // FUN_00499178, then the manager's own tail.
    skip_list(cursor, 8)?;
    skip_list(cursor, 4)?;
    skip(cursor, 41 + 9)?;
    assert!(cursor.offset > before);
    assert!(cursor.offset - before >= 4 * (7 + 14 * 3 + 4) + 81 + 12 + 9 + 5 + 28 + 50);
    Ok(())
}

/// The exploration manager, the AI's own words and groups, and its tuning values.
fn computer_tail(cursor: &mut Cursor<'_>) -> Result<Computer, Error> {
    let before = cursor.offset;
    skip_list(cursor, 4)?;
    skip(cursor, 2)?;
    skip_list(cursor, 4)?;
    // The AI's own words (`EEComputerPlayer::Load` from 0043229f): `+0xba0`, the land
    // favourite `+0xba8`, then `+0xedc`, four flag bytes, `+0xed8` and the Active flag `+0xef9`.
    let words = cursor.take(21)?;
    let active_at = cursor.offset - 1;
    let land_favorite = u32::from_le_bytes([words[4], words[5], words[6], words[7]]);
    let active = words[20];
    let groups = count(cursor)?;
    for _ in 0..groups {
        skip_list(cursor, 4)?;
        skip(cursor, 4 + 1)?;
    }
    // The tuning block (`FUN_00431697` sets the values; the loader reads them back), then pairs
    // and 34 more scalars.
    let tuning_at = cursor.offset;
    let tuning = cursor.take(TUNING_BYTES)?;
    let word = |at: u32| {
        let at = index(at);
        u32::from_le_bytes([tuning[at], tuning[at + 1], tuning[at + 2], tuning[at + 3]])
    };
    let computer = Computer {
        cheat: tuning[index(TUNING_CHEAT)],
        difficulty: word(TUNING_DIFFICULTY),
        cost_reduction_medium: f32::from_bits(word(TUNING_COST_MEDIUM)),
        cost_reduction_easy: i32::from_le_bytes(word(TUNING_COST_EASY).to_le_bytes()),
        cost_reduction_hard: i32::from_le_bytes(word(TUNING_COST_HARD).to_le_bytes()),
        tuning_at,
        land_favorite,
        sea_favorite: 0,
        air_favorite: 0,
        active,
        active_at,
        personnel_at: 0,
        personnel_count: 0,
    };
    skip_list(cursor, 4 + 4)?;
    // A word, a flag (`+0xf05`), then 32 words; the sea and air favourites are words 26 and 27.
    let closing = cursor.take(CLOSING_BYTES)?;
    let closing_word = |n: u32| {
        let at = index(CLOSING_WORDS_AT + 4 * n);
        u32::from_le_bytes([closing[at], closing[at + 1], closing[at + 2], closing[at + 3]])
    };
    let computer = Computer {
        sea_favorite: closing_word(CLOSING_SEA_FAVORITE),
        air_favorite: closing_word(CLOSING_SEA_FAVORITE + 1),
        ..computer
    };
    assert!(groups <= LIST_COUNT_MAX);
    assert!(cursor.offset - before >= 4 + 2 + 4 + 21 + 4 + TUNING_BYTES + 4 + 133);
    Ok(computer)
}

/// Skips a fixed run of bytes.
fn skip(cursor: &mut Cursor<'_>, bytes: u32) -> Result<(), Error> {
    assert!(bytes > 0, "a skip names something to skip");
    assert!(bytes <= SKIP_BYTES_MAX);
    let before = cursor.offset;
    cursor.take(bytes)?;
    assert_eq!(cursor.offset - before, bytes);
    Ok(())
}

/// A `u32` element count, bounded.
fn count(cursor: &mut Cursor<'_>) -> Result<u32, Error> {
    let count = cursor.u32()?;
    if count > LIST_COUNT_MAX {
        return Err(Error::Malformed);
    }
    assert!(count <= LIST_COUNT_MAX);
    assert!(cursor.offset >= 4);
    Ok(count)
}

/// Skips a list of fixed-size elements behind a `u32` count; returns the count.
fn skip_list(cursor: &mut Cursor<'_>, element_bytes: u32) -> Result<u32, Error> {
    assert!(element_bytes > 0 && element_bytes <= 64);
    let elements = count(cursor)?;
    let before = cursor.offset;
    cursor.take(elements * element_bytes)?;
    assert_eq!(cursor.offset - before, elements * element_bytes);
    Ok(elements)
}

/// Skips a list behind an `i32` count. The loaders loop `for i < n`, so a negative count is an
/// empty list.
fn skip_signed_list(cursor: &mut Cursor<'_>, element_bytes: u32) -> Result<u32, Error> {
    assert!(element_bytes > 0 && element_bytes <= 64);
    let elements = u32::try_from(cursor.i32()?).unwrap_or(0);
    if elements > LIST_COUNT_MAX {
        return Err(Error::Malformed);
    }
    let before = cursor.offset;
    cursor.take(elements * element_bytes)?;
    assert_eq!(cursor.offset - before, elements * element_bytes);
    Ok(elements)
}

/// Skips `lists` consecutive lists of fixed-size elements.
fn skip_lists(cursor: &mut Cursor<'_>, lists: u32, element_bytes: u32) -> Result<(), Error> {
    assert!(lists > 0 && lists <= EPOCH_SLOTS);
    let before = cursor.offset;
    for _ in 0..lists {
        skip_list(cursor, element_bytes)?;
    }
    assert!(cursor.offset - before >= lists * 4, "every list has a count");
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;

    /// A chunk of one player, the world, with nothing in it.
    pub(crate) fn empty_chunk() -> Vec<u8> {
        chunk((0, &[]))
    }

    /// Little-endian writers for building chunks by hand.
    fn word(bytes: &mut Vec<u8>, value: u32) {
        bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn words(bytes: &mut Vec<u8>, values: &[u32]) {
        values.iter().for_each(|value| word(bytes, *value));
    }

    fn string(bytes: &mut Vec<u8>, text: &[u8]) {
        word(bytes, u32::try_from(text.len()).unwrap() + 1);
        bytes.extend_from_slice(text);
        bytes.push(0);
    }

    /// A normal player with no upgrades, no tech tree and every list empty. `units` holds the
    /// already encoded unit entries and how many there are, all in bucket 0.
    fn player(bytes: &mut Vec<u8>, name: &[u8], units: (u32, &[u8])) {
        word(bytes, 0);
        words(bytes, &[0; 10]);
        words(bytes, &[0, 16]);
        bytes.extend_from_slice(&[0, 0]);
        words(bytes, &[7, 1]);
        words(bytes, &[0.5f32.to_bits(), 0.25f32.to_bits(), 1.0f32.to_bits()]);
        string(bytes, name);
        words(bytes, &[units.0, units.0]);
        bytes.extend_from_slice(units.1);
        words(bytes, &[0; 127]);
        bytes.push(0);
        // Goal-id counter, no tech tree, a word, the stockpile, no groups.
        word(bytes, 0);
        bytes.push(0);
        words(bytes, &[0, 7, 0, 0, 2500, 3000, 600, 1500, 1500, 0]);
        string(bytes, b"Human");
        words(bytes, &[0, 0, 0, 0]);
        (0..DIPLOMACY_SLOTS).for_each(|slot| {
            word(bytes, u32::from(slot > 1));
            bytes.push(0);
        });
        // No air traffic; the selected group; flags; the civilization.
        words(bytes, &[0, 0, 0, 0, 0, 0]);
        bytes.push(0);
        words(bytes, &[0, 0, 0, 0]);
        bytes.extend_from_slice(&[0, 0]);
        string(bytes, b"French");
        words(bytes, &[0; 2 * SAVED_GROUPS as usize]);
        string(bytes, b"French");
        // Improvements, a list, objects, an empty table, a word, events, three words, two lists.
        words(bytes, &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }

    fn chunk(units: (u32, &[u8])) -> Vec<u8> {
        let mut bytes = Vec::new();
        words(&mut bytes, &[1, 1, 1]);
        player(&mut bytes, b"World", units);
        bytes
    }

    /// A simple unit at tile (3, 4) with id 5 and half its hit points.
    fn simple_unit() -> Vec<u8> {
        let mut bytes = Vec::new();
        word(&mut bytes, 12);
        bytes.extend_from_slice(&[1, 0]);
        words(&mut bytes, &[3, 4, 5]);
        bytes.extend_from_slice(&[0, 0, 1]);
        words(&mut bytes, &[0, 0.5f32.to_bits(), 0, 0]);
        bytes
    }

    /// A player with no units reads to the end, with every reported field where it was put.
    #[test]
    fn reads_a_player_with_no_units() {
        let bytes = chunk((0, &[]));
        let mut players = Vec::new();
        let summary =
            read(&bytes, &mut |player| players.push(player), &mut |_| panic!("a unit")).unwrap();
        assert_eq!(summary.players, 1);
        assert_eq!(summary.simple_units + summary.complex_units + summary.absent_units, 0);
        let player = players[0];
        assert_eq!(
            (player.index, player.kind, player.name),
            (0, PlayerKind::Normal, &b"World"[..])
        );
        assert_eq!(player.color, [0.5, 0.25, 1.0]);
        assert_eq!(player.stockpile, [0, 0, 2500, 3000, 600, 1500, 1500]);
        assert_eq!((player.epoch, player.civilization), (None, &b"French"[..]));
        assert_eq!(player.diplomacy[..3], [0, 0, 1]);
        assert_eq!(player.chat_custom, 0, "the bytes after the stances, all 0 here");
    }

    /// A civilization given to a player reads back with its codes and name, at step 15 and again
    /// at step 17, and giving it twice, then an empty one, leaves the rest of the chunk as it
    /// was.
    #[test]
    fn sets_a_civilization() {
        let bytes = chunk((0, &[]));
        let mut out = std::vec![0u8; bytes.len() + 256];
        let given = (&b"Greek"[..], &[0x41u32, 0x82][..], (7, 9));
        let length = set_civilization(&bytes, 0, given, &mut out).unwrap().unwrap() as usize;
        let first = out[..length].to_vec();
        let player = find_player(&first, 0).unwrap().unwrap();
        assert_eq!(player.civilization, b"Greek");
        assert!(player.power_codes().eq([0x41, 0x82]));
        let again = &first[index(player.civilization_again.0)..index(player.civilization_again.1)];
        assert_eq!(&again[4..again.len() - 1], b"Greek", "the second copy");
        assert_eq!(set_civilization(&bytes, 3, given, &mut out), Ok(None), "no such player");
        let mut second = std::vec![0u8; length + 256];
        let empty = (&b""[..], &[][..], (0, 0));
        let length = set_civilization(&first, 0, empty, &mut second).unwrap().unwrap() as usize;
        let player = find_player(&second[..length], 0).unwrap().unwrap();
        assert_eq!((player.civilization, player.powers.len()), (&b""[..], 0));
        let kept = find_player(&bytes, 0).unwrap().unwrap();
        assert_eq!((kept.stockpile, kept.diplomacy), (player.stockpile, player.diplomacy));
        assert_eq!(
            &second[..index(kept.civilization_span.0)],
            &bytes[..index(kept.civilization_span.0)]
        );
    }

    /// The players in use are the header's second word: setting it changes only that word, reads
    /// back, and is refused at none or past the chunk's players.
    #[test]
    fn sets_the_players_in_use() {
        let mut bytes = chunk((0, &[]));
        let before = bytes.clone();
        assert_eq!(set_players_in_use(&mut bytes, 1), Ok(false), "already one in use");
        assert_eq!(bytes, before, "nothing changed");
        assert_eq!(set_players_in_use(&mut bytes, 2), Err(Error::Malformed), "past the players");
        assert_eq!(set_players_in_use(&mut bytes, 0), Err(Error::Malformed), "none");
        let mut two = Vec::new();
        words(&mut two, &[2, 2, 1]);
        player(&mut two, b"World", (0, &[]));
        player(&mut two, b"One", (0, &[]));
        assert_eq!(set_players_in_use(&mut two, 1), Ok(true));
        let summary = read(&two, &mut |_| {}, &mut |_| {}).unwrap();
        assert_eq!((summary.players, summary.players_in_use), (2, 1));
    }

    /// A present unit and an absent entry are read, and only the present one is reported.
    #[test]
    fn reads_a_unit_and_an_absent_entry() {
        let mut entries = simple_unit();
        word(&mut entries, 223);
        entries.push(0);
        let bytes = chunk((2, &entries));
        let mut units = Vec::new();
        let summary = read(&bytes, &mut |_| {}, &mut |unit| units.push(unit)).unwrap();
        assert_eq!((summary.simple_units, summary.absent_units), (1, 1));
        let unit = units[0];
        assert_eq!((unit.owner, unit.class_id, unit.tile_x, unit.tile_y), (0, 12, 3, 4));
        assert_eq!((unit.unit_id, unit.hit_points, unit.complex), (5, 0.5, false));
    }

    /// Units added one after another (past the 128 buckets) all read back where they were put,
    /// with the ids the serial counter gives, and the template keeps its own.
    #[test]
    fn added_units_read_back() {
        let mut bytes = chunk((1, &simple_unit()));
        for n in 0..200u32 {
            let mut out = std::vec![0u8; bytes.len() + 64];
            let (x, y) = (i32::try_from(n % 17).unwrap(), i32::try_from(n / 17).unwrap());
            let added = add_unit(&bytes, (0, 12), (x, y), &mut out).unwrap().unwrap();
            // The synthetic player's number is 1 and its counter starts at 7.
            assert_eq!(added.unit_id, (1 << 24) | (7 + n));
            out.truncate(added.length as usize);
            bytes = out;
        }
        let mut units = Vec::new();
        let mut players = Vec::new();
        read(&bytes, &mut |p| players.push(p.next_serial), &mut |u| units.push(u)).unwrap();
        assert_eq!(units.len(), 201);
        assert_eq!(players, [207], "the counter advanced");
        for n in 0..200u32 {
            let unit = units.iter().find(|u| u.unit_id == (1 << 24) | (7 + n)).unwrap();
            let tile = (i32::try_from(n % 17).unwrap(), i32::try_from(n / 17).unwrap());
            assert_eq!((unit.tile_x, unit.tile_y, unit.class_id), (tile.0, tile.1, 12));
            assert_eq!(unit.hit_points, 1.0);
        }
        assert!(units.iter().any(|u| u.unit_id == 5 && u.hit_points == 0.5), "the template");
    }

    /// A graft takes its template from the other chunk: a player with no units gets a copy of
    /// the source's unit where asked, whole, with its own counter's id, and a class neither
    /// chunk has is refused.
    #[test]
    fn a_grafted_unit_comes_from_the_source() {
        let source = chunk((1, &simple_unit()));
        let target = chunk((0, &[]));
        let mut out = std::vec![0u8; target.len() + 64];
        assert_eq!(add_unit(&target, (0, 12), (1, 1), &mut out), Err(Error::Unsupported));
        let added = add_unit_from(&target, &source, (0, 12), (9, 2), &mut out).unwrap().unwrap();
        assert_eq!(added.unit_id, (1 << 24) | 7, "the target player's counter");
        out.truncate(added.length as usize);
        let mut units = Vec::new();
        read(&out, &mut |_| {}, &mut |u| units.push(u)).unwrap();
        assert_eq!(units.len(), 1);
        assert_eq!((units[0].class_id, units[0].tile_x, units[0].tile_y), (12, 9, 2));
        assert_eq!(units[0].hit_points, 1.0);
        let mut more = std::vec![0u8; target.len() + 64];
        let refused = add_unit_from(&target, &source, (0, 13), (1, 1), &mut more);
        assert_eq!(refused, Err(Error::Unsupported));
    }

    /// A class with no unit to model on, a missing player, a tile off the grid and a short
    /// output are refused, each in its own way.
    #[test]
    fn adding_refuses_what_it_cannot_do() {
        let bytes = chunk((1, &simple_unit()));
        let mut out = std::vec![0u8; bytes.len() + 64];
        assert_eq!(add_unit(&bytes, (0, 13), (1, 1), &mut out), Err(Error::Unsupported));
        assert_eq!(add_unit(&bytes, (3, 12), (1, 1), &mut out), Ok(None));
        assert_eq!(add_unit(&bytes, (0, 12), (-1, 1), &mut out), Err(Error::Malformed));
        let mut short = std::vec![0u8; bytes.len()];
        assert_eq!(add_unit(&bytes, (0, 12), (1, 1), &mut short), Err(Error::OutputSmall));
    }

    /// Every proper prefix of a valid chunk is an error, and so is a trailing byte.
    #[test]
    fn truncated_or_long_chunks_are_errors() {
        let bytes = chunk((1, &simple_unit()));
        for length in 0..bytes.len() {
            assert!(read(&bytes[..length], &mut |_| {}, &mut |_| {}).is_err(), "{length}");
        }
        let mut long = bytes.clone();
        long.push(0);
        assert_eq!(read(&long, &mut |_| {}, &mut |_| {}), Err(Error::Malformed));
    }

    /// A unit count that disagrees with the buckets, too many players, or an unknown player
    /// kind is rejected.
    #[test]
    fn bad_counts_and_kinds_are_rejected() {
        let mut bytes = chunk((0, &[]));
        // The header, kind, ten words, upgrade counts, flags, ids, color and "World".
        let unit_count_at = 12 + 4 + 40 + 8 + 2 + 8 + 12 + 10;
        bytes[unit_count_at] = 1;
        assert_eq!(read(&bytes, &mut |_| {}, &mut |_| {}), Err(Error::Malformed));
        let mut bytes = chunk((0, &[]));
        bytes[0] = 18;
        assert_eq!(read(&bytes, &mut |_| {}, &mut |_| {}), Err(Error::Malformed));
        let mut bytes = chunk((0, &[]));
        bytes[12] = 3;
        assert_eq!(read(&bytes, &mut |_| {}, &mut |_| {}), Err(Error::Unsupported));
    }
}

#[cfg(test)]
mod goal_tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;

    fn word(bytes: &mut Vec<u8>, value: u32) {
        bytes.extend_from_slice(&value.to_le_bytes());
    }

    /// A goal of `kind` with the base's 18 bytes (except type 15) and `own` after it.
    fn encoded(kind: u8, own: &[u8]) -> Vec<u8> {
        let mut bytes = std::vec![kind];
        if kind != 15 {
            bytes.extend_from_slice(&[0; GOAL_BASE_BYTES as usize]);
        }
        bytes.extend_from_slice(own);
        bytes
    }

    fn read_one(bytes: &[u8]) -> Result<(Goal, u32), Error> {
        let mut cursor = Cursor { bytes, offset: 0 };
        let goal = goal(&mut cursor)?;
        Ok((goal, cursor.offset))
    }

    /// Every goal type the original's factory makes reads to its last byte with the fields the
    /// note gives it, the ids where the `RepairPointers` look them up; a type the factory makes
    /// nothing of, and a cut goal, are refused.
    #[test]
    fn every_goal_type_reads_exactly() {
        let mut own = Vec::new();
        [1.5f32, 2.5, 0.0].iter().for_each(|v| word(&mut own, v.to_bits()));
        own.extend_from_slice(&[0; 8]);
        let bytes = encoded(1, &own);
        let (goal, length) = read_one(&bytes).unwrap();
        assert_eq!(goal, Goal::Location { point: [1.5, 2.5, 0.0] });
        assert_eq!(length as usize, bytes.len());
        let mut own = Vec::new();
        [7u32, 9, 3, 4].iter().for_each(|v| word(&mut own, *v));
        let (goal, _) = read_one(&encoded(2, &own)).unwrap();
        assert_eq!(goal, Goal::AttackUnit { target: 7, group: 9 });
        let mut own = Vec::new();
        [12u32, 13].iter().for_each(|v| word(&mut own, *v));
        own.extend_from_slice(&[0; 1 + 12 + 1 + 12]);
        assert_eq!(read_one(&encoded(6, &own)).unwrap().0, Goal::Gather { target: 12, site: 13 });
        // A container goal with two passengers, then the garrison's own nine bytes.
        let mut own = Vec::new();
        [40u32, 2, 1, 2].iter().for_each(|v| word(&mut own, *v));
        own.extend_from_slice(&[0; 4 + 12 + 16]);
        let transport = encoded(7, &own);
        let expected = Goal::LoadTransport { container: 40, passengers: 2 };
        assert_eq!(
            read_one(&transport).unwrap(),
            (expected, u32::try_from(transport.len()).unwrap())
        );
        own.extend_from_slice(&[0; 9]);
        let garrison = encoded(12, &own);
        let expected = Goal::LoadGarrison { container: 40, passengers: 2 };
        assert_eq!(
            read_one(&garrison).unwrap(),
            (expected, u32::try_from(garrison.len()).unwrap())
        );
        let mut own = Vec::new();
        [5u32, 30, 31].iter().for_each(|v| word(&mut own, *v));
        own.extend_from_slice(&[0; 16]);
        let expected = Goal::UnloadTransport { transport: 5, tile: (30, 31) };
        assert_eq!(read_one(&encoded(8, &own)).unwrap().0, expected);
        let mut own = Vec::new();
        [2u32, 0, 0, 0, 0].iter().for_each(|v| word(&mut own, *v));
        own.extend_from_slice(&[0; 14]);
        assert_eq!(read_one(&encoded(10, &own)).unwrap().0, Goal::Explore { points: 2 });
        let heal = [1, 8, 0, 0, 0, 0, 0, 0, 0];
        let (goal, length) = read_one(&encoded(15, &heal)).unwrap();
        assert_eq!((goal, length), (Goal::HealUnit { target: Some(8) }, 10));
        assert_eq!(read_one(&encoded(15, &[0])).unwrap(), (Goal::HealUnit { target: None }, 2));
        for kind in [5, 13, 14, 16] {
            assert_eq!(read_one(&encoded(kind, &[0; 64])), Err(Error::Unsupported), "{kind}");
        }
        assert_eq!(read_one(&bytes[..bytes.len() - 1]), Err(Error::Truncated));
    }
}
