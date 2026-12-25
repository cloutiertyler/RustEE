//! The players chunk (kind 5) in full: `EEPPlayerHelper::Save` (0053f1b4) writes the players'
//! count, the players in use and the local player, then each player's kind
//! (`GetPlayerKind_0053f16d`) and its save: `EEPlayer::Save` (0055aaa8, with `RTSPlayer::Save`
//! 0055fdc0) for a person or the world, `EEComputerPlayer::Save` (0043ded9, `EEPlayer::Save`
//! then `crate::computer_fields`) for a computer player. Every unit is its class id, whether it
//! is there, whether it is complex, then `RTSUnit::Save` (00628e8e), `EEUnit::Save` (00616ebf)
//! and for a complex unit `EEComplexUnit::Save` (005e6c29) with its goals' saves.
//!
//! Each record is one [`Field`] description read and written by the same code
//! (`crate::persist`), in the layout `notes/scenario-players-format.md` gives, which
//! `crate::players` frames; fields are named by the offsets their loaders put them at, or by
//! position where the note has none. `crate::players` reads what play needs from the same bytes.

use crate::{
    Error,
    computer_fields::Computer,
    persist::{Field, List, Run, SignedList, Stream, record},
};

/// The most players a chunk holds (the world and sixteen).
pub const PLAYERS_MAX: u32 = crate::players::PLAYER_COUNT_MAX;
/// The units' hash buckets (`unit_id % 128`).
pub const BUCKETS: usize = 128;
/// The diplomacy table's slots and the saved control groups.
pub const STANCES: usize = 17;
pub const SAVED_GROUPS: usize = 20;
/// The tech tree's per-epoch counters, read whatever its epoch count says.
pub const EPOCHS: usize = EPOCH_COUNT as usize;
/// The epochs a tech tree may count.
pub const EPOCH_COUNT: u32 = 14;

/// A point of three floats (`GE3DPoint::Load`).
pub type Point3 = [f32; 3];
/// A tile point of two signed words (`FUN_00417198`).
pub type Point2 = [i32; 2];

/// The whole chunk.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chunk<'a> {
    /// The players in use, the world included (`+0x1c`).
    pub in_use: u32,
    /// `+0x18`: 1 in every file, likely the local player's index.
    pub local: u32,
    pub players: Run<'a, Player<'a>>,
}

impl<'a> Field<'a> for Chunk<'a> {
    fn blank() -> Self {
        let chunk = Chunk { in_use: 0, local: 0, players: Run::EMPTY };
        assert_eq!(chunk.players.count(), 0, "no players");
        chunk
    }

    fn persist<S: Stream<'a>>(&mut self, stream: &mut S) -> Result<(), Error> {
        let mut count = self.players.count();
        stream.u32(&mut count)?;
        if count > PLAYERS_MAX {
            return Err(Error::Malformed);
        }
        stream.u32(&mut self.in_use)?;
        stream.u32(&mut self.local)?;
        self.players.persist_counted(stream, count)?;
        assert!(count <= PLAYERS_MAX, "a bounded chunk");
        Ok(())
    }
}

/// One player: its kind (0 `EEPlayer`, 1 `EEComputerPlayer`), the player, and for a computer
/// player its managers and tuning.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Player<'a> {
    pub kind: u32,
    pub player: PlayerBody<'a>,
    /// Present exactly when `kind` is 1.
    pub computer: Option<Computer<'a>>,
}

impl<'a> Field<'a> for Player<'a> {
    fn blank() -> Self {
        let player = Player { kind: 0, player: PlayerBody::blank(), computer: None };
        assert!(player.computer.is_none(), "a person by default");
        player
    }

    fn persist<S: Stream<'a>>(&mut self, stream: &mut S) -> Result<(), Error> {
        stream.u32(&mut self.kind)?;
        // The game asserts on kind 3 and has no class for any other.
        if self.kind > 1 {
            return Err(Error::Unsupported);
        }
        self.player.persist(stream)?;
        let computer = self.computer.get_or_insert_with(Computer::blank);
        if self.kind == 1 {
            computer.persist(stream)?;
        } else {
            self.computer = None;
        }
        assert_eq!(self.computer.is_some(), self.kind == 1, "a computer's managers");
        Ok(())
    }
}

record! {
    /// One unit-class upgrade (`FUN_00627452`): the class, a name, sixteen levels, and a word
    /// the loader zeroes.
    pub struct Upgrade<'a> {
        pub class_id: u32,
        pub name: &'a [u8],
        pub levels: [i32; 16],
        pub zeroed: u32,
    }
}

/// The unit-class upgrades (`FUN_00627c45`): a count, a word the loader ignores (16), the
/// upgrades.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Upgrades<'a> {
    pub ignored: u32,
    pub upgrades: Run<'a, Upgrade<'a>>,
}

impl<'a> Field<'a> for Upgrades<'a> {
    fn blank() -> Self {
        let upgrades = Upgrades { ignored: 16, upgrades: Run::EMPTY };
        assert_eq!(upgrades.upgrades.count(), 0, "none");
        upgrades
    }

    fn persist<S: Stream<'a>>(&mut self, stream: &mut S) -> Result<(), Error> {
        let mut count = self.upgrades.count();
        stream.u32(&mut count)?;
        stream.u32(&mut self.ignored)?;
        self.upgrades.persist_counted(stream, count)?;
        assert_eq!(self.upgrades.count(), count, "every upgrade");
        Ok(())
    }
}

record! {
    /// `RTSPlayer::Load` (0055fc01): two flags, the next unit serial, the number, the colour,
    /// the name, the unit count, the units in their 128 buckets, a flag.
    pub struct Roster<'a> {
        pub flag_466: u8,
        pub flag_465: u8,
        pub next_serial: u32,
        pub number: u32,
        pub color: [f32; 3],
        pub name: &'a [u8],
        /// `+0x460`: the units that follow, in every file.
        pub unit_count: u32,
        pub buckets: [List<'a, Unit<'a>>; BUCKETS],
        pub flag_467: u8,
    }
}

record! {
    /// One tech's state in the tree: its id and three flags (`notes/economy.md` 4.6).
    pub struct Tech {
        pub id: u32,
        pub flags: [u8; 3],
    }
}

record! {
    /// The tech tree (`FUN_005bc1f2`).
    pub struct TechTree<'a> {
        pub epoch_count: u32,
        pub word_4f0: i32,
        pub techs: List<'a, Tech>,
        /// The current epoch (`+0x4e4`), the starting epoch (`+0x4e8`), the highest (`+0x4ec`).
        pub epochs: [u32; 3],
        /// One per epoch slot (`EETechTreeEpoch::LoadAdvanceCounter` 005bda10).
        pub advance_counters: [u32; EPOCHS],
    }
}

/// A flag, then the tree when it is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaybeTree<'a> {
    pub flag: u8,
    pub tree: Option<TechTree<'a>>,
}

impl<'a> Field<'a> for MaybeTree<'a> {
    fn blank() -> Self {
        let maybe = MaybeTree { flag: 0, tree: None };
        assert!(maybe.tree.is_none(), "no tree");
        maybe
    }

    fn persist<S: Stream<'a>>(&mut self, stream: &mut S) -> Result<(), Error> {
        stream.u8(&mut self.flag)?;
        let tree = self.tree.get_or_insert_with(TechTree::blank);
        if self.flag != 0 {
            if tree.epoch_count > EPOCH_COUNT {
                return Err(Error::Malformed);
            }
            tree.persist(stream)?;
            if tree.epoch_count > EPOCH_COUNT {
                return Err(Error::Malformed);
            }
        } else {
            self.tree = None;
        }
        assert_eq!(self.tree.is_some(), self.flag != 0, "a tree with its flag");
        Ok(())
    }
}

record! {
    /// A group (`FUN_005529cd`): a word, its units, a flag.
    pub struct Group<'a> {
        pub word: u32,
        pub units: List<'a, u32>,
        pub flag: u8,
    }
}

record! {
    /// A statistics row: a word, a flag, pairs.
    pub struct StatisticsRow<'a> {
        pub word: u32,
        pub flag: u8,
        pub pairs: List<'a, [u32; 2]>,
    }
}

record! {
    /// `EEPlayerStatistics` (0055de34): a name, a word, its rows.
    pub struct Statistics<'a> {
        pub name: &'a [u8],
        pub word: u32,
        pub rows: List<'a, StatisticsRow<'a>>,
    }
}

record! {
    /// A stance toward one player slot, then a flag.
    pub struct Stance {
        pub stance: u32,
        pub flag: u8,
    }
}

record! {
    /// One key of an air traffic control: the key and its pairs.
    pub struct ControlKey<'a> {
        pub key: u32,
        pub pairs: List<'a, [u32; 2]>,
    }
}

record! {
    /// `EEAirTrafficControl` (005435df): its keys and two words.
    pub struct AirTraffic<'a> {
        pub keys: List<'a, ControlKey<'a>>,
        pub words: [i32; 2],
    }
}

record! {
    /// The civilization (`FUN_00521b50`): its power codes, two words, two flags, its name.
    pub struct Civilization<'a> {
        pub powers: List<'a, u32>,
        pub word_34: u32,
        pub word_38: u32,
        pub flags: [u8; 2],
        pub name: &'a [u8],
    }
}

record! {
    /// A saved control group (`EESavedGroup`): a word and its units.
    pub struct SavedGroup<'a> {
        pub word: u32,
        pub units: List<'a, u32>,
    }
}

record! {
    /// A queued improvement: a key, a float, its items.
    pub struct Improvement<'a> {
        pub key: u32,
        pub value: f32,
        pub items: List<'a, u32>,
    }
}

record! {
    /// An objective-like record (`FUN_0049e277`).
    pub struct Objective<'a> {
        pub words: [u32; 4],
        pub rectangle: [i32; 4],
        pub half_a: u16,
        pub float: f32,
        pub flag: u8,
        pub words_b: [u32; 7],
        pub signed: [i32; 2],
        pub half_b: u16,
        pub word: u32,
        pub points: [Point2; 2],
        pub units: List<'a, u32>,
        pub tail: [u32; 3],
    }
}

/// A table of words: rows, columns, then the cells row by row (`+0xab8`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Table<'a> {
    pub rows: u32,
    pub columns: u32,
    pub cells: Run<'a, u32>,
}

impl<'a> Field<'a> for Table<'a> {
    fn blank() -> Self {
        let table = Table { rows: 0, columns: 0, cells: Run::EMPTY };
        assert_eq!(table.cells.count(), 0, "no cells");
        table
    }

    fn persist<S: Stream<'a>>(&mut self, stream: &mut S) -> Result<(), Error> {
        stream.u32(&mut self.rows)?;
        stream.u32(&mut self.columns)?;
        let cells = self.rows.checked_mul(self.columns).ok_or(Error::Malformed)?;
        self.cells.persist_counted(stream, cells)?;
        assert_eq!(self.cells.count(), cells, "every cell");
        Ok(())
    }
}

record! {
    /// A player event (`EEPPlayerEvent`, 0055e9ee).
    pub struct Event {
        pub words: [i32; 3],
        pub float: f32,
        pub flag: u8,
        pub tail: [i32; 3],
    }
}

record! {
    /// `EEPlayer::Load` (005575f3), the steps numbered as in the note's section 2.
    pub struct PlayerBody<'a> {
        /// 1: `+0xa44`.
        pub words_a44: [u32; 10],
        /// 2, 3.
        pub upgrades: Upgrades<'a>,
        /// 4.
        pub roster: Roster<'a>,
        /// 5: the global goal-id counter (`DAT_009424d8`).
        pub goal_counter: u32,
        /// 6.
        pub tree: MaybeTree<'a>,
        /// 7: `+0xb0c`, then the stockpile (`+0xaf0`).
        pub word_b0c: u32,
        pub stockpile: List<'a, i32>,
        /// 8.
        pub groups: List<'a, Group<'a>>,
        /// 9.
        pub statistics: Statistics<'a>,
        /// 10: `+0xb10`, `+0xb14`.
        pub words_b10: [u32; 2],
        /// 11.
        pub diplomacy: [Stance; STANCES],
        /// 12.
        pub air_traffic: List<'a, AirTraffic<'a>>,
        /// 13: the selected group (`EEGroup::virtual_7`): a word, its units, a word.
        pub selected_word: u32,
        pub selected_units: List<'a, u32>,
        pub selected_tail: u32,
        /// 14: `+0xa28`, a word, the shared line of sight (`+0xb3f`), `+0x9e0`.
        pub word_a28: u32,
        pub word_a2c: u32,
        pub shared_sight: u8,
        pub word_9e0: u32,
        /// 15.
        pub civilization: Civilization<'a>,
        /// 16.
        pub saved_groups: [SavedGroup<'a>; SAVED_GROUPS],
        /// 17: the civilization's name again.
        pub civilization_name: &'a [u8],
        /// 18.
        pub improvements: List<'a, Improvement<'a>>,
        /// 19.
        pub list_19: List<'a, u32>,
        /// 20.
        pub objectives: List<'a, Objective<'a>>,
        /// 21.
        pub table: Table<'a>,
        /// 22: `+0xa30`.
        pub word_a30: u32,
        /// 23.
        pub events: List<'a, Event>,
        /// 24.
        pub floats: [f32; 2],
        pub bytes: [u8; 4],
        /// 25: a word, a tile, two words (`FUN_00553b72`).
        pub list_25: List<'a, [u32; 5]>,
        /// 26.
        pub list_26: List<'a, u32>,
    }
}

record! {
    /// `RTSUnit::Restore` (00628d9e): the tile, the id, three flags.
    pub struct RtsUnit {
        pub tile: [i32; 2],
        pub unit_id: u32,
        pub flag_28: u8,
        pub flag_29: u8,
        pub flag_2b: u8,
    }
}

record! {
    /// `EEUnit::Restore` (00616dd5): `+0x38`, hit points over the class maximum, `+0x40`, a
    /// placeholder written as 0.
    pub struct EeUnit {
        pub word_38: u32,
        pub hit_points: f32,
        pub word_40: i32,
        pub placeholder: u32,
    }
}

/// One unit entry (`EEPlayer::virtual_12` 00558cdd): the class, whether a unit is there,
/// whether it is complex, then its fields.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unit<'a> {
    pub class_id: u32,
    pub present: u8,
    pub complex: u8,
    pub rts: RtsUnit,
    pub unit: EeUnit,
    /// Present exactly when the unit is there and complex.
    pub complex_unit: Option<ComplexUnit<'a>>,
}

impl<'a> Field<'a> for Unit<'a> {
    fn blank() -> Self {
        let unit = Unit {
            class_id: 0,
            present: 0,
            complex: 0,
            rts: RtsUnit::blank(),
            unit: EeUnit::blank(),
            complex_unit: None,
        };
        assert!(unit.complex_unit.is_none(), "an empty entry");
        unit
    }

    fn persist<S: Stream<'a>>(&mut self, stream: &mut S) -> Result<(), Error> {
        stream.u32(&mut self.class_id)?;
        stream.u8(&mut self.present)?;
        if self.present == 0 {
            self.complex_unit = None;
            return Ok(());
        }
        stream.u8(&mut self.complex)?;
        self.rts.persist(stream)?;
        self.unit.persist(stream)?;
        let complex = self.complex_unit.get_or_insert_with(ComplexUnit::blank);
        if self.complex != 0 {
            complex.persist(stream)?;
        } else {
            self.complex_unit = None;
        }
        assert_eq!(self.complex_unit.is_some(), self.complex != 0, "complex fields");
        assert_ne!(self.present, 0, "a unit is there");
        Ok(())
    }
}

record! {
    /// A waypoint: a point and two floats.
    pub struct Waypoint {
        pub point: Point3,
        pub floats: [f32; 2],
    }
}

record! {
    /// Step 6 of `EEComplexUnit::Restore` (from `LAB_005e5734`).
    pub struct ComplexState {
        pub word_300: u32,
        pub half_330: u16,
        /// `+0x33b`, `+0x334`, `+0x335`, the animation hold `+0x337`, `+0x33f`, `+0x33e`,
        /// `+0x336`, `+0x340`.
        pub flags: [u8; 8],
        pub float_218: f32,
        pub flag_33a: u8,
        pub word_1f8: u32,
        pub words: [u32; 2],
    }
}

record! {
    /// Step 7: the last attacker (`+0x1dc`), the reference whose loss strands the unit
    /// (`+0x1e0`), a float, a word, a flag, a word.
    pub struct Attacker {
        pub word_1dc: u32,
        pub word_1e0: u32,
        pub float: f32,
        pub word: u32,
        pub flag: u8,
        pub tail: u32,
    }
}

record! {
    /// Step 8: `+0x1fc`, two floats (`FUN_005e7b7d`), a flag, a colour, two flags, a word, a
    /// float.
    pub struct Appearance {
        pub word_1fc: u32,
        pub floats: [f32; 2],
        pub flag: u8,
        pub color: [f32; 3],
        pub flags: [u8; 2],
        pub word: u32,
        pub float: f32,
    }
}

record! {
    /// A goal queue (`LoadGoalQueues_005f5bad`): its goals, two words, a flag.
    pub struct GoalQueue<'a> {
        pub goals: List<'a, Goal<'a>>,
        pub words: [u32; 2],
        pub flag: u8,
    }
}

record! {
    /// Step 12: the 75 bytes of state.
    pub struct Motion {
        pub float_a: f32,
        pub flags_a: [u8; 2],
        pub words_a: [u32; 4],
        pub flag: u8,
        /// Read whatever the flag (`FUN_00417198`).
        pub point: Point2,
        pub signed: [i32; 2],
        pub float_b: f32,
        pub word_b: i32,
        pub flag_b: u8,
        /// Through `SetX`, `SetY`, `SetZ`.
        pub point3: Point3,
        pub float_c: f32,
        pub word_c: u32,
        pub half: u16,
        pub word_d: u32,
        pub flag_c: u8,
    }
}

record! {
    /// `EEComplexUnit::Restore` (005e191d) after `EEUnit::Restore`, the steps numbered as in the
    /// note's section 3.
    pub struct ComplexUnit<'a> {
        /// 1: the production queue's tech ids (`+0x4c`), another list, the occupants (`+0x6c`).
        pub production: SignedList<'a, u32>,
        pub list_2: SignedList<'a, u32>,
        pub occupants: SignedList<'a, u32>,
        /// 2.
        pub waypoints: SignedList<'a, Waypoint>,
        /// 3: the position (zero in the campaigns), the transformation (where the unit is),
        /// the high mode (`+0x342`), the scale, the animation frame (`+0x178`), two
        /// orientations, two words, `+0x1c0`, a word, `+0x1cc..+0x1d4`, the holder `+0x1d8`,
        /// a word.
        pub position: Point3,
        pub transformation: [f32; 16],
        pub high: u8,
        pub scale: f32,
        pub frame: u32,
        pub orientations: [Point3; 2],
        pub signed: [i32; 2],
        pub word_1c0: u32,
        pub word_1c4: u32,
        pub words_1cc: [u32; 3],
        pub holder: u32,
        pub word_1dc_before: u32,
        /// 4: floats (the count at `+0x2f4`).
        pub floats: SignedList<'a, f32>,
        /// 5: 30 words from `+0x210`: the item in production (`+0x25c`) at 4, the animation
        /// (`+0x260`) at 5, the reload timer (`+0x2a0`) at 15, the carried animation
        /// milliseconds (`+0x2fc`) at 26.
        pub words_210: [u32; 30],
        /// 6 to 8.
        pub state: ComplexState,
        pub attacker: Attacker,
        pub appearance: Appearance,
        /// 9.
        pub goal_queues: List<'a, GoalQueue<'a>>,
        /// 10: `+700`, `+0x2c0`, `+0x200`, `+0x1e4`.
        pub counters: [u32; 4],
        /// 11.
        pub list_11: SignedList<'a, u32>,
        /// 12.
        pub motion: Motion,
        /// 13.
        pub list_13: SignedList<'a, u32>,
        pub words_13: [u32; 2],
        pub point_13: Point3,
        pub word_13: u32,
    }
}

/// Step 5's words (`ComplexUnit::words_210`) by their place, each named for the unit field
/// `EEComplexUnit::Restore` (005e191d, its last branch) reads it into and `Save` (005e6c29)
/// writes it from. Every reader and writer of the record names a word through these.
impl ComplexUnit<'_> {
    /// `+0x210`, a flier's cruise altitude.
    pub const ALTITUDE_AT: usize = 0;
    /// `+0x238`, the speed.
    pub const SPEED_AT: usize = 1;
    /// `+0x220`, a flier's or ship's bob phase.
    pub const BOB_AT: usize = 2;
    /// `+0x21c`, `SetSpeed`'s floor (0054a55b), which nothing else reads.
    pub const SPEED_FLOOR_AT: usize = 3;
    /// `+0x25c`, the item in production (100000 for none).
    pub const PRODUCTION_AT: usize = 4;
    /// `+0x260`, the animation.
    pub const ANIMATION_AT: usize = 5;
    /// `+0x264`, the physics action.
    pub const PHYSICS_AT: usize = 6;
    /// `+0x268`, the order a flier steers by.
    pub const BANK_AT: usize = 7;
    /// `+0x26c`, an airport's runway layout.
    pub const RUNWAY_AT: usize = 8;
    /// `+0x224`, the exit angle.
    pub const EXIT_ANGLE_AT: usize = 9;
    /// `+0x29c`, the hit points seen at the last update, a ratio of the most.
    pub const SEEN_AT: usize = 10;
    /// `+0x294`, an airport's airplane being launched.
    pub const LAUNCH_AT: usize = 11;
    /// `+0x278`, which nothing reads.
    pub const WORD_278_AT: usize = 12;
    /// `+0x27c`, the milliseconds left on the item in production.
    pub const PRODUCTION_TIMER_AT: usize = 13;
    /// `+0x28c`, an airplane's flight time, a ratio of its stats'.
    pub const FLIGHT_AT: usize = 14;
    /// `+0x2a0`, the reload countdown.
    pub const RELOAD_AT: usize = 15;
    /// `+0x2a4`, the room left aboard.
    pub const ROOM_AT: usize = 16;
    /// `+0x2a8`, the rot countdown.
    pub const ROT_AT: usize = 17;
    /// `+0x2ac`, the countdown to the next look for targets.
    pub const SCAN_AT: usize = 18;
    /// `+0x2b8`, the countdown to the next gather, build or load action.
    pub const ACTION_TIMER_AT: usize = 19;
    /// `+0x290`, the hit-point regeneration countdown.
    pub const REGENERATION_AT: usize = 20;
    /// `+0x22c`, a healer's search countdown.
    pub const HEAL_SEARCH_AT: usize = 21;
    /// `+0x248`, the time spent sliding.
    pub const SLIDING_AT: usize = 22;
    /// `+0x2b4`, the ripple clock (display only).
    pub const RIPPLE_AT: usize = 23;
    /// `+0x280`, a missile's trail countdown (display only).
    pub const TRAIL_AT: usize = 24;
    /// `+0x2e4`, the rounds.
    pub const AMMUNITION_AT: usize = 25;
    /// `+0x2fc`, the animation's carried milliseconds.
    pub const CARRIED_AT: usize = 26;
    /// A word read and dropped.
    pub const DROPPED_AT: usize = 27;
    /// `+0x2e8`, the weapon mount the next shot leaves from.
    pub const MOUNT_AT: usize = 28;
    /// `+0x304`, the times updated (the checksum's unused bit 2).
    pub const UPDATES_AT: usize = 29;
}

const _: () = assert!(ComplexUnit::UPDATES_AT + 1 == 30, "the step's thirty words");

record! {
    /// `EEUnitGoal::Restore` (006285c3): `+8`, `+0x1c`, the goal's id `+0x14`, `+0x1d`, `+0xc`,
    /// `+0x10`.
    pub struct GoalBase {
        pub word_8: u32,
        pub flag_1c: u8,
        pub id: u32,
        pub flag_1d: u8,
        pub word_c: u32,
        pub word_10: u32,
    }
}

record! {
    /// `LoadContainerGoal_0061382c`: the container, the passengers, a float, a point, two
    /// tiles.
    pub struct ContainerGoal<'a> {
        pub container: u32,
        pub passengers: List<'a, u32>,
        pub float: f32,
        pub point: Point3,
        pub tiles: [Point2; 2],
    }
}

/// A goal's own fields, by type (`CreateGoalByType_0062841c`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GoalFields<'a> {
    /// 1, `EEUGLocation`: a point, a flag, a float, three flags.
    Location { point: Point3, flag: u8, float: f32, flags: [u8; 3] },
    /// 2, `EEUGAttackUnit`: the target, the attacker (`+0x2c`, the unit whose goal it is; the
    /// field is called `group` from an earlier reading), the target's tile.
    AttackUnit { target: u32, group: u32, tile: Point2 },
    /// 3: a point.
    AttackGround { point: Point3 },
    /// 4, `EEUGBuildRepair`: the building, two flags, a word, a flag.
    BuildRepair { target: u32, flags: [u8; 2], word: i32, flag: u8 },
    /// 6, `EEUGGather`: two objects, a flag, a point, a flag, a point.
    Gather { target: u32, site: u32, flag_a: u8, point_a: Point3, flag_b: u8, point_b: Point3 },
    /// 7, `EEUGLoadTransport`.
    LoadTransport { container: ContainerGoal<'a> },
    /// 8, `EEUGUnloadTransport`: the transport, the tile, then the shore tile (`+0x2c`) and the
    /// water point (`+0x24`), in that order (`Save` 00615f7f, `Restore` 00615de8).
    UnloadTransport { transport: u32, tile: Point2, tiles: [Point2; 2] },
    /// 9, `EEUGPatrol`: two words, a flag.
    Patrol { first: u32, second: u32, flag: u8 },
    /// 10, `EEUGExplore`: the tiles, a tile, two flags, a word.
    Explore { points: List<'a, Point2>, tile: Point2, flags: [u8; 2], word: u32 },
    /// 11, `EEUGCastCalamity`: the unit, the object, three words.
    CastCalamity { unit: u32, object: u32, words: [i32; 3] },
    /// 12, `EEUGLoadGarrison`: the container goal, the count (`+0x6c`), the class it becomes
    /// (`+0x68`), in that order (`Save` 006145c2, `Load` 00614437), and a flag.
    LoadGarrison { container: ContainerGoal<'a>, words: [i32; 2], flag: u8 },
    /// 15, `EEUGHealUnit`, which reads no base: a flag, then the unit and a word when set.
    HealUnit { flag: u8, target: Option<(u32, u32)> },
}

/// A goal: its type, the base (every type but 15) and its own fields.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Goal<'a> {
    pub kind: u8,
    pub base: GoalBase,
    pub fields: GoalFields<'a>,
}

impl<'a> GoalFields<'a> {
    /// The blank fields of a goal type, or `None` for a type the original makes no goal of.
    fn blank_of(kind: u8) -> Option<GoalFields<'a>> {
        let (point, tile) = ([0.0; 3], [0; 2]);
        let container = ContainerGoal::blank();
        let fields = match kind {
            1 => GoalFields::Location { point, flag: 0, float: 0.0, flags: [0; 3] },
            2 => GoalFields::AttackUnit { target: 0, group: 0, tile },
            3 => GoalFields::AttackGround { point },
            4 => GoalFields::BuildRepair { target: 0, flags: [0; 2], word: 0, flag: 0 },
            6 => GoalFields::Gather {
                target: 0,
                site: 0,
                flag_a: 0,
                point_a: point,
                flag_b: 0,
                point_b: point,
            },
            7 => GoalFields::LoadTransport { container },
            8 => GoalFields::UnloadTransport { transport: 0, tile, tiles: [tile; 2] },
            9 => GoalFields::Patrol { first: 0, second: 0, flag: 0 },
            10 => GoalFields::Explore { points: List::EMPTY, tile, flags: [0; 2], word: 0 },
            11 => GoalFields::CastCalamity { unit: 0, object: 0, words: [0; 3] },
            12 => GoalFields::LoadGarrison { container, words: [0; 2], flag: 0 },
            15 => GoalFields::HealUnit { flag: 0, target: None },
            _ => return None,
        };
        assert_eq!(fields.kind(), kind, "the type's own fields");
        Some(fields)
    }

    /// The goal type these fields belong to.
    pub fn kind(&self) -> u8 {
        let kind = match self {
            GoalFields::Location { .. } => 1,
            GoalFields::AttackUnit { .. } => 2,
            GoalFields::AttackGround { .. } => 3,
            GoalFields::BuildRepair { .. } => 4,
            GoalFields::Gather { .. } => 6,
            GoalFields::LoadTransport { .. } => 7,
            GoalFields::UnloadTransport { .. } => 8,
            GoalFields::Patrol { .. } => 9,
            GoalFields::Explore { .. } => 10,
            GoalFields::CastCalamity { .. } => 11,
            GoalFields::LoadGarrison { .. } => 12,
            GoalFields::HealUnit { .. } => 15,
        };
        assert!(kind > 0 && kind <= 15, "a type the factory makes");
        kind
    }

    fn persist<S: Stream<'a>>(&mut self, stream: &mut S) -> Result<(), Error> {
        let kind = self.kind();
        self.persist_own(stream)?;
        assert_eq!(self.kind(), kind, "the type is kept");
        Ok(())
    }

    fn persist_own<S: Stream<'a>>(&mut self, stream: &mut S) -> Result<(), Error> {
        match self {
            GoalFields::Location { point, flag, float, flags } => {
                point.persist(stream)?;
                flag.persist(stream)?;
                float.persist(stream)?;
                flags.persist(stream)
            }
            GoalFields::AttackUnit { target, group, tile } => {
                target.persist(stream)?;
                group.persist(stream)?;
                tile.persist(stream)
            }
            GoalFields::AttackGround { point } => point.persist(stream),
            GoalFields::BuildRepair { target, flags, word, flag } => {
                target.persist(stream)?;
                flags.persist(stream)?;
                word.persist(stream)?;
                flag.persist(stream)
            }
            GoalFields::Gather { target, site, flag_a, point_a, flag_b, point_b } => {
                target.persist(stream)?;
                site.persist(stream)?;
                flag_a.persist(stream)?;
                point_a.persist(stream)?;
                flag_b.persist(stream)?;
                point_b.persist(stream)
            }
            GoalFields::LoadTransport { container } => container.persist(stream),
            GoalFields::UnloadTransport { transport, tile, tiles } => {
                transport.persist(stream)?;
                tile.persist(stream)?;
                tiles.persist(stream)
            }
            GoalFields::Patrol { first, second, flag } => {
                first.persist(stream)?;
                second.persist(stream)?;
                flag.persist(stream)
            }
            GoalFields::Explore { points, tile, flags, word } => {
                points.persist(stream)?;
                tile.persist(stream)?;
                flags.persist(stream)?;
                word.persist(stream)
            }
            GoalFields::CastCalamity { unit, object, words } => {
                unit.persist(stream)?;
                object.persist(stream)?;
                words.persist(stream)
            }
            GoalFields::LoadGarrison { container, words, flag } => {
                container.persist(stream)?;
                words.persist(stream)?;
                flag.persist(stream)
            }
            GoalFields::HealUnit { flag, target } => heal(stream, flag, target),
        }
    }
}

/// `EEUGHealUnit::Restore` (00612d04): a flag, then the unit and a word when it is set.
fn heal<'a, S: Stream<'a>>(
    stream: &mut S,
    flag: &mut u8,
    target: &mut Option<(u32, u32)>,
) -> Result<(), Error> {
    stream.u8(flag)?;
    if *flag == 0 {
        *target = None;
        return Ok(());
    }
    let (unit, word) = target.get_or_insert((0, 0));
    stream.u32(unit)?;
    stream.u32(word)?;
    assert!(target.is_some(), "a target with the flag");
    assert_ne!(*flag, 0, "the flag set");
    Ok(())
}

impl<'a> Field<'a> for Goal<'a> {
    fn blank() -> Self {
        let fields = GoalFields::blank_of(1).expect("a location goal");
        let goal = Goal { kind: 1, base: GoalBase::blank(), fields };
        assert_eq!(goal.fields.kind(), goal.kind, "the fields match the type");
        goal
    }

    fn persist<S: Stream<'a>>(&mut self, stream: &mut S) -> Result<(), Error> {
        stream.u8(&mut self.kind)?;
        if self.fields.kind() != self.kind {
            // Types 5, 13, 14 and any other make no goal in the original, which then calls
            // through a null object.
            self.fields = GoalFields::blank_of(self.kind).ok_or(Error::Unsupported)?;
        }
        if self.kind != 15 {
            self.base.persist(stream)?;
        }
        self.fields.persist(stream)?;
        assert_eq!(self.fields.kind(), self.kind, "the fields match the type");
        Ok(())
    }
}

/// Reads a whole unpacked players chunk.
pub fn read(chunk: &[u8]) -> Result<Chunk<'_>, Error> {
    let read: Chunk<'_> = crate::persist::read_whole(chunk)?;
    assert!(read.players.count() <= PLAYERS_MAX, "checked by persist");
    assert!(chunk.len() >= 12, "the three words at least");
    Ok(read)
}

/// The bytes [`write`] writes for `chunk`.
pub fn bytes(chunk: &Chunk<'_>) -> Result<u32, Error> {
    let bytes = crate::persist::measure(chunk)?;
    assert!(bytes >= 12, "the three words at least");
    assert!(chunk.players.count() <= PLAYERS_MAX, "a bounded chunk");
    Ok(bytes)
}

/// Writes `chunk` into `output`; returns the bytes written.
pub fn write(chunk: &Chunk<'_>, output: &mut [u8]) -> Result<u32, Error> {
    let written = crate::persist::write(chunk, output)?;
    assert!(written >= 12, "the three words at least");
    assert!(crate::index(written) <= output.len(), "inside the output");
    Ok(written)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::persist::measure;
    use std::{vec, vec::Vec};

    /// `elements` encoded as a list in a buffer of their own, leaked for the test's lifetime.
    fn list<T: Field<'static>>(elements: &[T]) -> List<'static, T> {
        let bytes = elements.iter().map(|e| measure(e).unwrap()).sum::<u32>();
        let buffer: &'static mut [u8] = vec![0u8; bytes as usize].leak();
        List::encode(elements, buffer).unwrap()
    }

    fn run<T: Field<'static>>(elements: &[T]) -> Run<'static, T> {
        let bytes = elements.iter().map(|e| measure(e).unwrap()).sum::<u32>();
        let buffer: &'static mut [u8] = vec![0u8; bytes as usize].leak();
        Run::encode(elements, buffer).unwrap()
    }

    /// A computer player whose scenario listed tasks for its soldiers reads through both readers,
    /// the skipping one and this one, which gives the tasks back in the file's order; a list cut
    /// short does not.
    #[test]
    fn a_computer_player_s_listed_tasks_are_read() {
        use crate::computer_fields::GroupTask;
        let task = |target: u32| GroupTask { words: [target, 2], ..GroupTask::blank() };
        let signed = |tasks: &[GroupTask]| {
            let buffer: &'static mut [u8] = vec![0u8; 42 * tasks.len()].leak();
            SignedList::encode(tasks, buffer).unwrap()
        };
        let bodied = || {
            let mut body = PlayerBody::blank();
            body.stockpile = list(&[0; 7]);
            let mut tree = TechTree::blank();
            tree.epoch_count = 14;
            body.tree = MaybeTree { flag: 1, tree: Some(tree) };
            body
        };
        let mut computer = Computer::blank();
        computer.combat.tasks = signed(&[task(9), task(8), task(7)]);
        computer.combat.hostile_tasks = signed(&[task(5)]);
        let world = Player { kind: 0, player: bodied(), computer: None };
        let mut body = bodied();
        body.roster.number = 1;
        let player = Player { kind: 1, player: body, computer: Some(computer) };
        let chunk = Chunk { in_use: 2, local: 1, players: run(&[world, player]) };
        let mut out = vec![0u8; bytes(&chunk).unwrap() as usize];
        assert_eq!(write(&chunk, &mut out).unwrap() as usize, out.len());
        let summary = crate::players::read(&out, &mut |_| {}, &mut |_| {}).unwrap();
        assert_eq!(summary.computer_players, 1, "skipped over whole");
        let read_back = read(&out).unwrap();
        let computer = read_back.players.iter().nth(1).unwrap().computer.unwrap();
        let targets: Vec<u32> = computer.combat.tasks.iter().map(|t| t.words[0]).collect();
        assert_eq!(targets, [9, 8, 7]);
        assert_eq!(computer.combat.hostile_tasks.count(), 1);
        let short = &out[..out.len() - 42];
        assert!(read(short).is_err(), "cut short");
        assert!(crate::players::read(short, &mut |_| {}, &mut |_| {}).is_err());
    }

    /// A players chunk built from nothing, as a world would build one: the world and a computer
    /// player with a stockpile, a tech tree and one complex unit walking to a point. The reader
    /// play uses (`crate::players`) reads it back: the players, the stockpile, the epoch, the
    /// unit's id, tile, transformation and goal.
    #[test]
    fn a_chunk_built_from_nothing_reads_back() {
        let mut unit = Unit::blank();
        (unit.class_id, unit.present, unit.complex) = (12, 1, 1);
        unit.rts.tile = [5, 6];
        unit.rts.unit_id = 0x0100_0000;
        unit.unit.hit_points = 1.0;
        let mut complex = ComplexUnit::blank();
        complex.transformation[3] = 5.5;
        let mut goal = Goal::blank();
        goal.fields =
            GoalFields::Location { point: [7.0, 8.0, 0.0], flag: 0, float: 0.0, flags: [0; 3] };
        let queue = GoalQueue { goals: list(&[goal]), words: [0; 2], flag: 0 };
        complex.goal_queues = list(&[queue]);
        unit.complex_unit = Some(complex);
        let mut players = Vec::new();
        for number in 0..2u32 {
            let mut body = PlayerBody::blank();
            body.roster.number = number;
            body.roster.name = if number == 0 { b"World" } else { b"Computer" };
            body.stockpile = list(&[0, 0, 100, 200, 300, 400, 500]);
            let mut tree = TechTree::blank();
            tree.epoch_count = 14;
            tree.epochs = [3, 3, 13];
            body.tree = MaybeTree { flag: 1, tree: Some(tree) };
            let mut player = Player { kind: number, player: body, computer: None };
            if number == 1 {
                player.player.roster.unit_count = 1;
                player.player.roster.buckets[0] = list(&[unit]);
                player.computer = Some(Computer::blank());
            }
            players.push(player);
        }
        let chunk = Chunk { in_use: 2, local: 1, players: run(&players) };
        let mut out = vec![0u8; bytes(&chunk).unwrap() as usize];
        assert_eq!(write(&chunk, &mut out).unwrap() as usize, out.len());
        let (mut names, mut units) = (Vec::new(), Vec::new());
        let summary = crate::players::read(
            &out,
            &mut |p| names.push((p.name, p.stockpile, p.epoch)),
            &mut |u| units.push(u),
        )
        .unwrap();
        assert_eq!((summary.players, summary.computer_players), (2, 1));
        assert_eq!(names[1], (&b"Computer"[..], [0, 0, 100, 200, 300, 400, 500], Some(3)));
        assert_eq!(units.len(), 1);
        assert_eq!((units[0].unit_id, units[0].tile_x, units[0].tile_y), (0x0100_0000, 5, 6));
        assert_eq!(units[0].transform.unwrap()[3], 5.5);
        let point = [7.0, 8.0, 0.0];
        assert_eq!(units[0].goal, Some(crate::players::Goal::Location { point }));
        assert_eq!(read(&out).unwrap(), chunk, "and the same fields");
    }
}
