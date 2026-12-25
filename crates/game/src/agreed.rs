//! The game the players agreed and its start: one description of a random-map game, whoever
//! asked for it (the skirmish setup, a LAN room, a command), and the one order in which its world
//! is made ready for the first tick.
//!
//! - **[`Agreed`]** is what the original's peers share before a random map is built: the game
//!   options (0xa9, `EEGameOptions`), the sixteen player blocks (0x5b) and the start's seed
//!   (0x5d). `lockstep::original_guest_map` reads one from the messages.
//! - **[`Terms`]** are those options as the game takes them: every word in its range
//!   (`EEGameOptions::AssignChecked_00524b8f`, [`crate::set_up::assign_checked`]), the presets
//!   they name looked up in the user's tables, the blocks seated ([`crate::create_game`]) and a
//!   random starting epoch drawn.
//! - **[`World::start_agreed`]** runs the start in the original's order:
//!   1. `EEGameState::CreateGame` (0052599b): the computer seats' players constructed (a draw
//!      each), every seat's stockpile and civilization points, the stances and the spectators;
//!   2. the generator's units, made as `PlaceStartingUnitsAndWalls_0066b921` and
//!      `CreateRandomMapResourceObjects_0066f0d5` make them, a building finished as made;
//!   3. `EEWorld::SetUpGame` (0052e7c8): the population limit, then
//!      `CreatePlayers_0052f327` player by player (`World::create_generated_players`) with the
//!      variant's hit points, the civilizations' held powers, the speed and the flags, and the
//!      revealed map last.
//!
//! **The random starting epoch** (options `+0x3e0` = 14) **[sure]**. CreateGame hands the
//! generator the raw options (0066d402's first argument, kept at `EERandomMap+0x40c`), so a
//! script reads `$StartEpoch` as 14, none of its named epochs, whatever is drawn after. Only once
//! the map stands is the epoch drawn, `RandomIntInRange(0, +0x3e4)` from a generator seeded with
//! the map's seed (`[0x91977c]+0x54`), into the game state's own options.
//!
//! **No civilization** **[sure]**. CreateGame gives a seat points (`dbworld` row 0x4c) and no
//! civilization: a person buys one in play (0x7e), a computer player picks its nation on its
//! first think (0043d3ab). The caller passes any it wants besides, which is the port's own.

use crate::computer::{ATTRIBUTE_COUNT, Attribute, Difficulty};
use crate::create_game::{BLOCKS, Block, COMPUTER, SPECTATOR, Seats, first_replenish, seats};
use crate::techs::EPOCH_COUNT;
use crate::variant::Variant;
use crate::world::{PLAYER_COUNT_MAX, STOCKPILE_SLOTS, World};

/// The starting epoch that stands for a random one.
pub const EPOCH_RANDOM: u32 = 14;
/// The largest map size the generator knows.
pub const SIZE_MAX: u32 = 5;
/// `dbworld`'s row of the civilization points a seat starts with.
const POINTS_ROW: u32 = 0x4c;

const _: () = assert!(EPOCH_RANDOM == EPOCH_COUNT as u32, "one past the last epoch");

/// A random-map game as its players agreed it, words as the options message sends them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Agreed<'a> {
    /// The map script's name, without `.rmv` (`+0x3a8`).
    pub map: &'a [u8],
    /// The start's seed: the map's and the synchronized generator's (0x5d, 004bee57).
    pub seed: u32,
    pub blocks: [Block; BLOCKS],
    /// The speed setting, 0 to 3 (`+0x3d4`).
    pub speed: u32,
    /// 0 to 5 (`+0x3dc`).
    pub map_size: u32,
    /// 0 to 13, or [`EPOCH_RANDOM`] (`+0x3e0`).
    pub starting_epoch: u32,
    /// 0 to 13 (`+0x3e4`).
    pub ending_epoch: u32,
    /// The variant, a position in `dbgamevariant` (`+0x3e8`).
    pub variant: u32,
    /// The starting resources, a place in the lobby's list (`+0x3ec`).
    pub resources: u32,
    /// For all players together, 0 for none (`+0x3f0`).
    pub population_limit: u32,
    /// The wonders a victory takes (`+0x3f4`).
    pub wonders: u32,
    /// 0 easy, 1 medium, 2 hard (`+0x3f8`).
    pub difficulty: u32,
    /// Victory allowed (`+0x400`).
    pub victory: bool,
    /// `+0x401`.
    pub lock_teams: bool,
    /// `+0x403`.
    pub reveal_map: bool,
    /// `+0x404`.
    pub cheat_codes: bool,
    /// Points limit a civilization bought in play (`+0x406`).
    pub custom_civilizations: bool,
}

/// The bytes of the user's tables the options name things in.
#[derive(Clone, Copy, Debug)]
pub struct Files<'a> {
    /// `dbstartingresources.dat`.
    pub starting_resources: &'a [u8],
    /// `dbgamevariant.dat`.
    pub variants: &'a [u8],
    /// `dbworld.dat`.
    pub world: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// No script name.
    Script,
    /// A map size past [`SIZE_MAX`], which has no dimensions (00524e1f).
    Size,
    /// A starting epoch below 0, which the options' check keeps (it compares them signed).
    Epoch,
    /// Fewer than two players who are not spectators.
    Players,
    /// A table does not read.
    Table(&'static str),
}

/// The agreed game's options as the game takes them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Terms {
    pub seed: u32,
    pub seats: Seats,
    pub map_size: u8,
    /// `$StartEpoch` as the map's script reads it: 14 for a random start.
    pub script_epoch: u8,
    /// Every player's starting epoch (drawn, for a random one), and the last it may reach.
    pub epochs: (u8, u8),
    /// The starting resources' place in the list, which the computer players play by.
    pub resources: u32,
    pub stockpile: [i32; STOCKPILE_SLOTS],
    pub speed: f32,
    /// The variant's gather-time factor (`0xc4`) and the rest the simulation reads.
    pub variant: (f32, Variant),
    /// The variant's calamity damage factor (`0xe0`), which the calamity classes load with.
    pub damage_factor: f32,
    pub population_limit: u32,
    /// Victory allowed, and the wonders it takes.
    pub victory: (bool, u8),
    pub difficulty: Difficulty,
    /// The computer seats' first replenish in minutes, low and high (attribute 89).
    pub first_replenish: (u32, u32),
    /// The civilization points every seat but a spectator starts with.
    pub civilization_points: i32,
    pub lock_teams: bool,
    pub reveal_map: bool,
    pub cheat_codes: bool,
    pub custom_civilizations: bool,
}

/// A unit the generator placed, by its `dbobjects` position, in the order it is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// The world player, 0 the world.
    pub owner: u8,
    pub class: u16,
    pub x: f32,
    pub y: f32,
    /// The facing `CreateUnitAtPoint` (0061e99b) is given; none for an object on its tile.
    pub facing: Option<f32>,
}

/// What a started world borrows besides its rules.
pub struct Lent<'a> {
    pub animals: &'a [crate::herds::Animal],
    pub herds: &'a mut [crate::herds::Herd],
    /// The civilization categories (`dbcivilization`).
    pub categories: &'a [crate::civilization::Category],
}

impl core::fmt::Debug for Lent<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Lent").field("animals", &self.animals.len()).finish_non_exhaustive()
    }
}

/// The presets NeoEE's own `dbstartingresources` adds after the base game's five, "Unlimited"
/// (5) and "NoResources" (6): food, wood, stone, gold and iron (`notes/neoee.md` 4). A room
/// names its preset by its place, so a machine with the base game's table must know them too.
pub const NEOEE_PRESETS: [[i32; 5]; 2] =
    [[16_771_834, 16_771_834, 16_771_834, 16_771_834, 2_030_037_754], [0; 5]];
/// The presets the base game's table lists.
const BASE_PRESETS: u32 = 5;
const _: () = assert!(BASE_PRESETS == crate::computer::UNLIMITED_RESOURCES, "Unlimited is next");

/// The starting resources at `wanted` in the lobby's list, food, wood, stone, gold and iron, and
/// how long the list is: the records with an index, in file order (the loader 004d4bc3 skips
/// the rest) **[likely: that it appends them in that order]**. The base game's list is gone on
/// with by [`NEOEE_PRESETS`].
pub fn preset(file: &[u8], wanted: u32) -> Result<([i32; 5], u32), Error> {
    use db::generated::dbstartingresources::{RECORD_BYTES, Row};
    let table =
        db::Table::parse(file, RECORD_BYTES).map_err(|_| Error::Table("dbstartingresources"))?;
    let listed = || {
        let rows = (0..table.count()).filter_map(|at| table.record(at).and_then(Row::new));
        rows.filter(|row| row.index() >= 0)
    };
    let own = u32::try_from(listed().count()).expect("a table's records");
    let added = if own == BASE_PRESETS { &NEOEE_PRESETS[..] } else { &[] };
    let count = own + u32::try_from(added.len()).expect("two");
    // A place past the list is put back to the first (00524b8f).
    let kept = if wanted < count { wanted } else { 0 };
    if let Some(amounts) = kept.checked_sub(own).and_then(|at| added.get(crate::map::index(at))) {
        assert!(own == BASE_PRESETS, "only the base game's list is gone on with");
        return Ok((*amounts, count));
    }
    let row = listed().nth(crate::map::index(kept));
    let amounts = row.map_or([0; 5], |r| [r.food(), r.wood(), r.stone(), r.gold(), r.iron()]);
    assert!(own <= table.count(), "a record each at most");
    assert!(count == 0 || kept < count, "a preset of the list");
    Ok((amounts, count))
}

/// The positive integer, or the two, of `dbworld`'s row `at`.
fn world_integer(file: &[u8], at: u32) -> Result<i32, Error> {
    use db::generated::dbworld::{RECORD_BYTES, Row};
    let table = db::Table::parse(file, RECORD_BYTES).map_err(|_| Error::Table("dbworld"))?;
    let row = table.record(at).and_then(Row::new).ok_or(Error::Table("dbworld"))?;
    assert!(at < table.count(), "a row of the table");
    assert!(!file.is_empty(), "a table read");
    Ok(row.integer_value())
}

/// The starting epoch a random one becomes, drawn from the map's `seed` up to the `ending` epoch
/// as sent, which the port holds to the last there is.
pub fn drawn_epoch(seed: u32, ending: u32) -> u8 {
    let high = i32::try_from(ending.min(u32::from(EPOCH_COUNT) - 1)).expect("an epoch");
    let drawn = rts_engine::random::Random::with_state(seed).integer(0, high);
    let epoch = u8::try_from(drawn).expect("an epoch from 0");
    assert!(u32::from(epoch) <= ending, "not past the end");
    assert!(epoch < EPOCH_COUNT, "an epoch");
    epoch
}

impl Agreed<'_> {
    /// The options' ten words, in a file header's order (`notes/players.md` 6).
    pub fn words(&self) -> [u32; 10] {
        let words = [
            self.speed,
            0,
            self.variant,
            self.map_size,
            self.starting_epoch,
            self.ending_epoch,
            self.resources,
            self.population_limit,
            self.wonders,
            self.difficulty,
        ];
        assert_eq!(words[1], 0, "a random map");
        assert_eq!(words[4], self.starting_epoch, "in the header's order");
        words
    }

    /// The starting epoch CreateGame takes once the map stands, and the last epoch: `kept` are
    /// the checked words.
    fn epochs(&self, kept: &[u32; 10]) -> (u8, u8) {
        let last = u32::from(EPOCH_COUNT) - 1;
        let epoch = |word: u32| u8::try_from(word.min(last)).expect("an epoch");
        let start = if kept[4] == EPOCH_RANDOM {
            drawn_epoch(self.seed, self.ending_epoch)
        } else {
            epoch(kept[4])
        };
        let end = epoch(kept[5]).max(start);
        assert!(start <= end, "the end is not before the start");
        assert!(end < EPOCH_COUNT, "an epoch");
        (start, end)
    }
}

impl Terms {
    /// The terms of `agreed`, its presets looked up in `files`, the computer players' first
    /// replenish in their `attributes`.
    pub fn read(
        agreed: &Agreed<'_>,
        files: Files<'_>,
        attributes: &[Attribute; ATTRIBUTE_COUNT],
    ) -> Result<Terms, Error> {
        if agreed.map.is_empty() {
            return Err(Error::Script);
        }
        if agreed.map_size > SIZE_MAX {
            return Err(Error::Size);
        }
        let seats = seats(&agreed.blocks);
        if seats.placed() < 2 {
            return Err(Error::Players);
        }
        let (amounts, resources) = preset(files.starting_resources, agreed.resources)?;
        let variants =
            crate::variant::count(files.variants).map_err(|_| Error::Table("dbgamevariant"))?;
        let kept = crate::set_up::assign_checked(agreed.words(), resources, variants);
        let factors = crate::variant::read(files.variants, kept[2])
            .map_err(|_| Error::Table("dbgamevariant"))?;
        let speeds =
            crate::speed::SpeedTable::read(files.world).map_err(|_| Error::Table("dbworld"))?;
        let difficulty = match kept[9] {
            0 => Difficulty::Easy,
            1 => Difficulty::Medium,
            _ => Difficulty::Hard,
        };
        let [food, wood, stone, gold, iron] = amounts;
        let terms = Terms {
            seed: agreed.seed,
            seats,
            map_size: u8::try_from(kept[3]).expect("at most five"),
            script_epoch: u8::try_from(kept[4]).map_err(|_| Error::Epoch)?,
            epochs: agreed.epochs(&kept),
            resources: kept[6],
            stockpile: [0, 0, food, wood, stone, gold, iron],
            speed: crate::speed::speed_of_setting(kept[0], speeds.lobby),
            variant: (factors.gather, factors.variant),
            damage_factor: factors.calamity_damage,
            population_limit: kept[7],
            victory: (agreed.victory, u8::try_from(kept[8]).expect("at most thirty")),
            difficulty,
            first_replenish: first_replenish(attributes),
            civilization_points: world_integer(files.world, POINTS_ROW)?,
            lock_teams: agreed.lock_teams,
            reveal_map: agreed.reveal_map,
            cheat_codes: agreed.cheat_codes,
            custom_civilizations: agreed.custom_civilizations,
        };
        assert!(terms.seats.placed() >= 2, "a game to start");
        assert!(terms.epochs.0 <= terms.epochs.1, "a start before the end");
        Ok(terms)
    }

    /// The slots the world holds: the world's own and one a seat.
    pub fn slots(&self) -> u8 {
        let count = u8::try_from(self.seats.seats().len() + 1).expect("at most sixteen seats");
        assert!(count >= 3, "the world and two players at least");
        assert!(usize::from(count) <= PLAYER_COUNT_MAX, "slots the world has");
        count
    }

    /// The world players computers play, one bit each.
    pub fn computers(&self) -> u32 {
        let seated = (1u8..).zip(self.seats.seats());
        let mask = seated.filter(|(_, s)| s.kind == COMPUTER).fold(0u32, |m, (p, _)| m | 1 << p);
        assert_eq!(mask & 1, 0, "the world is nobody's");
        assert!(mask >> self.slots() == 0, "only seats");
        mask
    }

    /// The world players people sit in, spectators among them, one bit each.
    pub fn people(&self) -> u32 {
        let every = (1u32 << self.slots()) - 2;
        let mask = every & !self.computers();
        assert_eq!(mask & self.computers(), 0, "one or the other");
        assert_eq!((mask | self.computers()).count_ones() + 1, u32::from(self.slots()), "all");
        mask
    }

    /// Each generator player's starting-citizen cap (`player+0xa6c`, from the block's `+0x2c`),
    /// in the generator's order; a place with no player is uncapped.
    pub fn citizens(&self) -> [u32; BLOCKS] {
        let mut caps = [u32::MAX; BLOCKS];
        let placed = self.seats.seats().iter().filter(|s| s.kind != SPECTATOR);
        for (cap, seat) in caps.iter_mut().zip(placed) {
            *cap = seat.citizens;
        }
        assert!(usize::from(self.seats.placed()) <= BLOCKS, "a cap a player");
        assert_eq!(caps.len(), BLOCKS, "a place a block");
        caps
    }

    /// Whether the generator's players `a` and `b` (from 0) are allied, which groups them in the
    /// map's record order.
    pub fn generator_allied(&self, a: usize, b: usize) -> bool {
        let owners = self.seats.generator_owners();
        let (Some(first), Some(second)) = (owners.get(a + 1), owners.get(b + 1)) else {
            return false;
        };
        let allied = self.seats.allied(*first, *second);
        assert!(!allied || a != b, "two players");
        assert!(!allied || (*first != 0 && *second != 0), "two seats");
        allied
    }
}

impl<'a> World<'a> {
    /// Makes a world that holds only its map and rules ready for the first tick of the game
    /// `terms` describe, in the original's order (the module's), with the generator's `units` in
    /// the order it made them. `civilizations` gives slots the power codes of a civilization they
    /// start with, which no game of the original's has. The world was made with the terms' seed
    /// and slots. Returns how many units stand.
    pub fn start_agreed(
        &mut self,
        terms: &Terms,
        units: &[Placed],
        lent: Lent<'a>,
        civilizations: &[(u8, &[u16])],
    ) -> u32 {
        assert_eq!(self.tick(), 0, "before the first tick");
        assert_eq!(self.player_count(), terms.slots(), "a slot a seat");
        // CreateGame, before the map.
        self.construct_computer_players(&terms.seats, terms.first_replenish);
        self.seat_lobby(&terms.seats);
        for (slot, seat) in (1u8..).zip(terms.seats.seats()) {
            self.set_stockpile(slot, terms.stockpile);
            if seat.kind != SPECTATOR {
                self.set_civilization_points(slot, terms.civilization_points);
            }
        }
        // The generator. No building joins a town as it is made: `CreatePlayers` offers each one
        // (`notes/players.md` 9.13).
        self.stop_towns();
        for placed in units {
            let at = (placed.x, placed.y);
            if let Ok(id) = self.spawn_facing(placed.owner, placed.class, at, placed.facing) {
                self.finish_generated(id);
                // The start is no load (`DAT_00918e98` is clear), so a starting building clears
                // the scenery painted before it as any other does (006368f4).
                if let Some(index) = self.index_of(id) {
                    self.clear_ground(index);
                }
            }
        }
        self.start_towns();
        // SetUpGame: the limit and the variant stand before the players are made.
        self.set_population_limit(terms.population_limit);
        self.set_game_epochs(i32::from(terms.epochs.0), i32::from(terms.epochs.1));
        self.set_gather_factor(terms.variant.0);
        self.set_variant(terms.variant.1);
        self.set_handicap_level(match terms.difficulty {
            Difficulty::Easy => 0,
            Difficulty::Medium => 1,
            Difficulty::Hard | Difficulty::Other => 2,
        });
        self.set_animals(lent.animals, lent.herds);
        let mut epochs = [(0u8, 0u8); BLOCKS];
        let players = terms.seats.seats().len();
        epochs[..players].fill(terms.epochs);
        self.create_generated_players(&epochs[..players], terms.computers());
        self.start_variant_hit_points(false);
        for (slot, codes) in civilizations {
            let mut record =
                crate::civilization_record::Record::premade(lent.categories, &[], codes);
            self.set_up_civilization(&mut record, *slot, lent.categories);
        }
        self.set_conquest(terms.victory.0);
        self.set_wonders_needed(terms.victory.1);
        self.take_speed(terms.speed);
        self.set_civilization_rules(lent.categories, terms.custom_civilizations);
        let mut options = self.options();
        options.teams_locked = u8::from(terms.lock_teams);
        options.cheats_allowed = u8::from(terms.cheat_codes);
        self.set_options(options);
        // Who sees each building as the game starts, so that one lost in its first tick counts.
        assert_eq!(self.restore_fog_images(&[]), 0, "nobody remembers anything yet");
        if terms.reveal_map {
            assert!(self.reveal_map() > 0, "a map with tiles");
        }
        // SetUpGame's last steps rebuild the active deque from the complex-unit list
        // (`FUN_00530989`, at the end of 0052e7c8, whatever the game's kind).
        self.order_start_list();
        assert_eq!(self.tick(), 0, "set up, not run");
        u32::try_from(self.units().len()).expect("a bounded table")
    }

    /// The speed a game starts at, when a step takes it; else the world keeps its own.
    fn take_speed(&mut self, speed: f32) {
        let speeds = rts_engine::time::SPEED_MIN..=rts_engine::time::SPEED_MAX;
        if speeds.contains(&speed) {
            self.set_speed(speed);
            assert_eq!(self.speed().to_bits(), speed.to_bits(), "taken");
        }
        assert!(speeds.contains(&self.speed()), "a speed a step takes");
    }
}
