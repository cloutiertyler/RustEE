//! The random-map game setup (form 26, the "Multi/Single Setup Screen(Lobby)";
//! `notes/interface.md` 8): the players' slots and the game's options as the original's lobby
//! keeps them (`EEGameOptions`, `notes/players.md` 6), the rules its events change them by, and
//! the checks Start makes before a game begins. No I/O: the form (`crate::lobby`) and the world
//! builder (`crate::skirmish`) read and write it.

/// Slots the game's options hold, one a block of the lobby's (`EEGameOptions`). A game NeoEE hosts
/// can seat people and computers past the form's: its room has ten rows.
pub const SLOTS: usize = 16;
/// Slots the form serves: the per-slot controls are enabled only for slots below 8
/// (`FUN_005cc14a`), and an original's room sends as many. Settings written before the rest were
/// kept hold these alone.
pub const FORM_SLOTS: usize = 8;
/// Player colours, cycled by the colour button (`EEUIELEIncChangeColor` 005ca237 wraps past 15
/// to 0, `EEUIELEDecChangeColor` 005ca33e below 0 to 15).
pub const COLOURS: u8 = 16;
/// Teams a slot can join besides none **[guess: the team combo's entries are not read]**.
pub const TEAMS: u8 = 4;
/// Epochs 0 to 13; a starting epoch of 14 is drawn at random (`notes/players.md` 4).
pub const EPOCHS: u8 = 14;
pub const RANDOM_EPOCH: u8 = 14;
/// Map sizes, tiny (0) to gigantic (5) (`EEGameOptions::GetMapDimensions` 00524e1f).
pub const SIZES: u8 = 6;
/// The most wonders this screen offers (the base game's `dbworld` row 77). Settings read back
/// may hold more, as a NeoEE room can ask for (`game::victory::WONDERS_MAX`).
pub const WONDERS_MAX: u8 = 6;
/// The population limit's drop-down steps by 50 (`EEUIELEGameUnitLimit` 005cf7db).
pub const POPULATION_STEP: u32 = 50;
/// Difficulty levels (options `+0x3f8`, below 3 in `FUN_00524b8f`).
pub const DIFFICULTIES: u8 = 3;
/// Game speeds the drop-down offers (options `+0x3d4`, below 4 in `EEUIELEGameSpeed`
/// 005cf53a and the options' copy, 00524f9b); the lobby's default is 1
/// (`EEGameOptions::SetLobbyDefaults` 00524ed6).
pub const SPEEDS: u8 = 4;
pub const SPEED_DEFAULT: u8 = 1;

const _: () = assert!(
    FORM_SLOTS <= SLOTS && SLOTS <= 16 && COLOURS as usize >= SLOTS,
    "a colour for every slot"
);
const _: () = assert!(RANDOM_EPOCH == EPOCHS && WONDERS_MAX <= 6, "the options' ranges");

/// Who plays a slot. The options store the person as type 1, a computer player as type 0 and
/// an open slot as type 3 (`FUN_005cc757` names them: 0 "computer", 1 and 2 the player's name, 3
/// "open"); the random-map button gives the person slot 0 and a computer slot 1
/// (`EEUIESPERandomMap::ProcessEvent` 005d817a) **[sure]**.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Human,
    Computer,
    /// An open slot (type 3), which a guest may take.
    Open,
    /// A closed slot (type 4): a single-player lobby's slots beyond the second start closed.
    Closed,
    /// A person who watches (type 2, "Observer", 0x762a): a world player out of the game from
    /// the start with the whole map in sight (`game::create_game`, `SPECTATOR`), with no start
    /// on a random map (`notes/interface.md`, Observers).
    Observer,
}

impl Kind {
    /// Whether the slot takes part: Start counts types 0 and 1 (`FUN_005c9d54`).
    pub fn plays(self) -> bool {
        let plays = matches!(self, Kind::Human | Kind::Computer);
        assert!(!plays || !matches!(self, Kind::Open | Kind::Closed), "an empty slot sits out");
        assert!(!plays || self != Kind::Observer, "an observer only watches");
        plays
    }

    /// Whether the slot takes a world player: `CreateGame` (0052599b) seats types 0, 1 and 2.
    pub fn seated(self) -> bool {
        let seated = self.plays() || self == Kind::Observer;
        assert!(!seated || !matches!(self, Kind::Open | Kind::Closed), "an empty slot is none");
        seated
    }

    /// Whether a person sits there: types 1 and 2 (a player or an observer).
    pub fn person(self) -> bool {
        let person = matches!(self, Kind::Human | Kind::Observer);
        assert!(!person || self.seated(), "a person is seated");
        person
    }
}

/// A slot's civilization when it starts with none, as every player of the original's does.
pub const NO_CIVILIZATION: u8 = u8::MAX;

/// One slot's settings: who plays it, its civilization (a position among the premade
/// civilizations, `dbpremadecivs`), its colour (`dbcolortable` position, block `+0x24`) and its
/// team (block `+0x28`, 0 for none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub kind: Kind,
    pub civilization: u8,
    pub colour: u8,
    pub team: u8,
}

/// Game types, by the option's value (`+0x3d8`, `DAT_00918bf4`): a random map, a scenario (1), a
/// saved game (2), as the original sends them (`lockstep::original_lobby`).
pub const GAME_TYPES: u8 = 3;
/// The citizen bonus combo lists 1 to 20 (`FUN_005ce4bd` adds `%d` for 1 to 0x14); a block's
/// `+0x2c` holds the entry plus one, 0 until one is chosen.
pub const CITIZENS_MAX: u8 = 20;

/// What the lobby's Game Type, citizen bonus, Ready and Record Games controls keep
/// (`lobby_messages`): the game type `+0x3d8`, the Record Games option `DAT_00918c21`, each
/// block's citizens `+0x2c` and ready flag `+0x35`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extras {
    pub game_type: u8,
    pub record_games: bool,
    /// The other five game option check boxes, by [`crate::lobby_messages::Check`]'s index.
    pub checks: [bool; crate::lobby_messages::CHECK_COUNT],
    pub citizens: [u8; SLOTS],
    pub ready: [bool; SLOTS],
    /// The single-player menu's Player Name box was empty, so the person plays as "Human".
    pub unnamed: bool,
}

/// The game a setup asks for. Option words by their `EEGameOptions` offsets: map type `+0x3a8`
/// (the generator's position), size `+0x3dc`, epochs `+0x3e0` and `+0x3e4`, resources `+0x3ec`,
/// victory `+0x400`, wonders `+0x3f4`, population `+0x3f0`, variant `+0x3e8`, difficulty
/// `+0x3f8`, speed `+0x3d4`. The seed is the port's: the generator's and the random epoch's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub slots: [Slot; SLOTS],
    pub map_type: u16,
    pub map_size: u8,
    pub epoch_start: u8,
    pub epoch_end: u8,
    pub resources: u8,
    pub victory: bool,
    pub wonders: u8,
    pub population_limit: u32,
    pub variant: u8,
    pub difficulty: u8,
    pub speed: u8,
    pub seed: u32,
    pub extras: Extras,
}

/// What the user's data offers to choose from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choices {
    /// The map types (top-level random map scripts).
    pub map_types: u16,
    /// The starting resources (`dbstartingresources` records with an index).
    pub resources: u8,
    /// The game variants the lobby lists (`dbgamevariant` positions whose `listed` is set).
    pub variants: Vec<u8>,
    /// The population limit's range (`dbworld` row 26) and the lobby's default (row 27).
    pub population: (u32, u32),
    pub population_default: u32,
    /// The citizens count every block starts with (`dbworld` row 48's integer, 5), which the
    /// host's own connection writes into each block (`EEHost::HandleClientConnectionRequest`
    /// 004c26ff, its part for the first connection) **[sure]**.
    pub citizens: u8,
}

/// Why Start refuses (`FUN_005c9d54`, with the string each shows).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Fewer than two players (0x274f in single player).
    OnePlayer,
    /// No human player (0x274a).
    NoHuman,
    /// Two human players share a colour (0x2720).
    SameColour,
    /// Every player on the person's team (0x76cb).
    OneTeam,
}

impl Problem {
    /// The language DLL's message for it, in a game alone (over the network too few players
    /// is 0x2719, when `DAT_00918c24` marks one).
    pub fn string_id(self) -> u32 {
        let id = match self {
            Problem::OnePlayer => 0x274f,
            Problem::NoHuman => 0x274a,
            Problem::SameColour => 0x2720,
            Problem::OneTeam => 0x76cb,
        };
        assert!(id > 0x2700, "a message of the lobby's range");
        assert!(id < 0x8000, "a string id");
        id
    }
}

/// An option of the game, as the form's drop-downs choose them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    MapType,
    MapSize,
    Resources,
    EpochStart,
    EpochEnd,
    Population,
    Wonders,
    Variant,
    Difficulty,
    Speed,
}

/// The next of `count` values after `value`, or the one before, wrapping.
fn wrap(value: u32, count: u32, forward: bool) -> u32 {
    assert!(count > 0, "something to choose from");
    let value = value.min(count - 1);
    let next = if forward { (value + 1) % count } else { (value + count - 1) % count };
    assert!(next < count, "among the values");
    assert!(count == 1 || next != value, "a change when there is a choice");
    next
}

/// A setup in progress: the settings and what they choose from.
#[derive(Clone, Debug)]
pub struct Setup {
    pub settings: Settings,
    pub choices: Choices,
}

impl Setup {
    /// A fresh single-player setup: the person in slot 0 and a computer player in slot 1, in
    /// colours 0 and 1 (`EEUIESPERandomMap` 005d817a), the rest open, each in its block's own
    /// colour (`original_kick::SLOT_COLOURS`); the options as the lobby's
    /// defaults set them (`EEGameOptions::SetLobbyDefaults` 00524ed6: medium map, random
    /// starting epoch to the last, the last resources, the first variant and map type), with
    /// victory allowed as the options' own constructor has it (00524987) and 3 wonders. No player
    /// has a civilization: each chooses one as the game starts (`crate::civ_in_game`).
    pub fn new(choices: Choices, seed: u32) -> Setup {
        assert!(choices.population.0 <= choices.population.1, "a range");
        let open = Slot { kind: Kind::Open, civilization: NO_CIVILIZATION, colour: 0, team: 0 };
        // The blocks' first colours, which the host's own connection sets them up with
        // (`EEHost::HandleClientConnectionRequest` 004c26ff, its part for a single-player lobby).
        // It closes every block past the second there; over the network those stay open.
        let mut slots = core::array::from_fn(|block| {
            let colour = lockstep::original_kick::SLOT_COLOURS[block];
            let colour = u8::try_from(colour).expect("sixteen colours");
            Slot { kind: Kind::Closed, colour, ..open }
        });
        slots[0] = Slot { kind: Kind::Human, ..open };
        slots[1] = Slot { kind: Kind::Computer, ..slots[1] };
        let population_default =
            choices.population_default.clamp(choices.population.0, choices.population.1);
        let settings = Settings {
            slots,
            map_type: 0,
            map_size: 1,
            epoch_start: RANDOM_EPOCH,
            epoch_end: EPOCHS - 1,
            resources: choices.resources.saturating_sub(1),
            victory: true,
            wonders: 3,
            population_limit: population_default,
            variant: choices.variants.first().copied().unwrap_or(0),
            difficulty: 1,
            speed: SPEED_DEFAULT,
            seed,
            extras: Extras { citizens: [choices.citizens; SLOTS], ..Extras::default() },
        };
        let made = Setup { settings, choices };
        assert_eq!(made.playing().count(), 2, "the person and one computer player");
        assert!(made.check().is_ok(), "the defaults start");
        assert!(made.settings.epoch_end >= made.starting_epoch(), "a start before the end");
        made
    }

    /// The slots that play, with their slot numbers, in slot order: world slots 1, 2, ... in
    /// this order.
    pub fn playing(&self) -> impl Iterator<Item = (u8, Slot)> + '_ {
        let found = (0u8..).zip(self.settings.slots).filter(|(_, s)| s.kind.plays());
        assert!(self.settings.slots.len() == SLOTS, "every slot");
        assert!(self.settings.slots[0].kind.person(), "a person keeps slot 0");
        found
    }

    /// Changes slot `slot`'s player: the person's slot stays the person's; another cycles
    /// between a computer player, open and closed, the three entries of a slot's list
    /// (`LobbyFillPlayerTypes_005cc8a5`, kind 1; `EEUIELEChangePlayerType` 005ca51d). The block keeps its settings, its
    /// colour too, whoever else has it: the message changes the type alone
    /// (`EEMPlayerInformation::Execute` 004baa62, kind 0). Returns whether it changed.
    pub fn cycle_kind(&mut self, slot: usize) -> bool {
        assert!(slot < FORM_SLOTS, "a slot of the form");
        if slot == 0 {
            return false;
        }
        let next = match self.settings.slots[slot].kind {
            Kind::Computer => Kind::Open,
            Kind::Open => Kind::Closed,
            Kind::Closed | Kind::Human | Kind::Observer => Kind::Computer,
        };
        self.settings.slots[slot].kind = next;
        assert!(self.settings.slots[slot].colour < COLOURS, "a colour of the table");
        assert_ne!(self.settings.slots[slot].kind, Kind::Human, "never a second person");
        true
    }

    /// Sets slot `slot`'s player to the entry chosen in its list: a computer player, open or
    /// closed (`EEUIELEChangePlayerType::ProcessEvent` 005ca51d); the person's slot stays the
    /// person's. Returns whether it changed.
    pub fn set_kind(&mut self, slot: usize, kind: Kind) -> bool {
        assert!(slot < FORM_SLOTS, "a slot of the form");
        assert_ne!(kind, Kind::Human, "never a second person");
        if slot == 0 || self.settings.slots[slot].kind == kind {
            return false;
        }
        self.settings.slots[slot].kind = kind;
        true
    }

    /// The colour button: the next colour, or the one before, wrapping over the sixteen
    /// (`EEUIELEIncChangeColor`, `EEUIELEDecChangeColor`) **[sure]**. Clashes are allowed until
    /// Start.
    pub fn step_colour(&mut self, slot: usize, forward: bool) {
        assert!(slot < FORM_SLOTS, "a slot of the form");
        let before = self.settings.slots[slot].colour;
        let next = wrap(u32::from(before), u32::from(COLOURS), forward);
        self.settings.slots[slot].colour = u8::try_from(next).expect("below sixteen");
        assert!(self.settings.slots[slot].colour < COLOURS);
        assert_ne!(self.settings.slots[slot].colour, before, "a colour button changes it");
        assert!(self.settings.slots[0].kind.person(), "colours leave the people alone");
    }

    /// The team drop-down: none, then teams 1 to [`TEAMS`] (`EEUIELEChangeTeam` 005ca44a).
    pub fn cycle_team(&mut self, slot: usize, forward: bool) {
        assert!(slot < FORM_SLOTS, "a slot of the form");
        let before = self.settings.slots[slot].team;
        let team = wrap(u32::from(before), u32::from(TEAMS) + 1, forward);
        self.settings.slots[slot].team = u8::try_from(team).expect("a few teams");
        assert!(self.settings.slots[slot].team <= TEAMS, "none or a team");
        assert_ne!(self.settings.slots[slot].team, before, "the team changes");
    }

    /// Slot `slot`'s citizen bonus, the entry plus one (`EEUIELEChangeCitizenBonus` 005c992b
    /// sends it as player message 4); 0 clears it. Whether it changed.
    pub fn set_citizens(&mut self, slot: usize, value: u8) -> bool {
        assert!(slot < FORM_SLOTS, "a slot of the form");
        assert!(value <= CITIZENS_MAX, "an entry of the list");
        let changed = self.settings.extras.citizens[slot] != value;
        self.settings.extras.citizens[slot] = value;
        assert_eq!(self.settings.extras.citizens[slot], value);
        changed
    }

    /// One of the lobby's other game option check boxes
    /// ([`crate::lobby_messages::Check`], options 0xc to 0x10).
    pub fn set_check(&mut self, check: crate::lobby_messages::Check, on: bool) {
        self.settings.extras.checks[check.index()] = on;
        assert_eq!(self.settings.extras.checks[check.index()], on);
    }

    /// Moves option `choice` to its next value, or the one before, as its drop-down does.
    pub fn cycle(&mut self, choice: Choice, forward: bool) {
        let before = self.settings.clone();
        let step = |value: u8, count: u32| {
            u8::try_from(wrap(u32::from(value), count.max(1), forward)).expect("a byte")
        };
        let s = &before;
        match choice {
            Choice::MapType => {
                let count = u32::from(self.choices.map_types.max(1));
                self.settings.map_type = u16::try_from(wrap(u32::from(s.map_type), count, forward))
                    .expect("among the map types");
            }
            Choice::MapSize => self.settings.map_size = step(s.map_size, u32::from(SIZES)),
            Choice::Resources => {
                self.settings.resources = step(s.resources, u32::from(self.choices.resources));
            }
            Choice::EpochStart => self.set_epoch_start(step(s.epoch_start, u32::from(EPOCHS) + 1)),
            Choice::EpochEnd => self.cycle_epoch_end(forward),
            Choice::Population => self.cycle_population(forward),
            Choice::Wonders => self.settings.wonders = step(s.wonders, u32::from(WONDERS_MAX) + 1),
            Choice::Variant => self.cycle_variant(forward),
            Choice::Difficulty => {
                self.settings.difficulty = step(s.difficulty, u32::from(DIFFICULTIES));
            }
            Choice::Speed => self.settings.speed = step(s.speed, u32::from(SPEEDS)),
        }
        assert_eq!(self.settings.slots, before.slots, "options leave the slots alone");
        assert!(self.settings.map_size < SIZES && self.settings.wonders <= WONDERS_MAX);
        assert!(self.settings.epoch_end < EPOCHS, "an ending epoch");
    }

    /// The starting epoch (`EEUIELEGameEpochStart` 005cf994): an ending epoch below it is
    /// raised to it; the random epoch (14) counts as 0 for that **[sure]**.
    pub fn set_epoch_start(&mut self, epoch: u8) {
        assert!(epoch <= RANDOM_EPOCH, "an epoch or the random one");
        self.settings.epoch_start = epoch;
        let floor = if epoch == RANDOM_EPOCH { 0 } else { epoch };
        self.settings.epoch_end = self.settings.epoch_end.max(floor);
        assert!(self.settings.epoch_end >= floor, "the end is not before the start");
        assert!(self.settings.epoch_end < EPOCHS, "a real epoch");
        assert_eq!(self.settings.epoch_start, epoch, "the start as chosen");
    }

    /// The ending epoch's drop-down lists the epochs from the starting one (all of them with a
    /// random start; `FUN_005ce2c4`, `EEUIELEEpochEnd` 005cf8e8) **[sure]**.
    fn cycle_epoch_end(&mut self, forward: bool) {
        let start = self.settings.epoch_start;
        let first = if start == RANDOM_EPOCH { 0 } else { start };
        let count = u32::from(EPOCHS - first);
        let at = u32::from(self.settings.epoch_end.saturating_sub(first));
        let next = first + u8::try_from(wrap(at, count, forward)).expect("an epoch");
        self.settings.epoch_end = next;
        assert!(next >= first && next < EPOCHS, "from the start to the last");
        assert!(count >= 1, "the starting epoch at least");
        assert_eq!(self.settings.epoch_start, start, "the start stays");
    }

    /// The population limit: the range's low end plus steps of 50, up to its high end
    /// (`EEUIELEGameUnitLimit`) **[sure]**.
    fn cycle_population(&mut self, forward: bool) {
        let (low, high) = self.choices.population;
        let count = (high - low) / POPULATION_STEP + 1;
        let at = (self.settings.population_limit.clamp(low, high) - low) / POPULATION_STEP;
        self.settings.population_limit = low + wrap(at, count, forward) * POPULATION_STEP;
        assert!(self.settings.population_limit >= low, "in the range");
        assert!(self.settings.population_limit <= high, "in the range");
        assert_eq!((self.settings.population_limit - low) % POPULATION_STEP, 0, "on a step");
    }

    /// The variant: the next of those listed (`EEUIELEGameVariant` 005cf682 counts only the
    /// variants whose flag is set).
    fn cycle_variant(&mut self, forward: bool) {
        let listed = &self.choices.variants;
        if listed.is_empty() {
            return;
        }
        let at = listed.iter().position(|v| *v == self.settings.variant).unwrap_or(0);
        let count = u32::try_from(listed.len()).expect("a few variants");
        let next = wrap(u32::try_from(at).expect("a few"), count, forward);
        self.settings.variant = listed[next as usize];
        assert!(listed.contains(&self.settings.variant), "a listed variant");
        assert!((next as usize) < listed.len());
    }

    /// Start's checks (`FUN_005c9d54`, the random-map branch) **[sure for the checks, likely
    /// for which types count]**: at least two players; a human among them; no two humans in one
    /// colour (the loop looks at type 1 only); and, when the person has a team, someone not on
    /// it.
    pub fn check(&self) -> Result<(), Problem> {
        let players: Vec<Slot> = self.playing().map(|(_, s)| s).collect();
        if players.len() < 2 {
            return Err(Problem::OnePlayer);
        }
        let humans: Vec<u8> =
            players.iter().filter(|s| s.kind == Kind::Human).map(|s| s.colour).collect();
        if humans.is_empty() {
            return Err(Problem::NoHuman);
        }
        let mut seen = [false; COLOURS as usize];
        for colour in &humans {
            if core::mem::replace(&mut seen[usize::from(*colour)], true) {
                return Err(Problem::SameColour);
            }
        }
        let team = self.settings.slots[0].team;
        if team != 0 && players.iter().all(|s| s.team == team) {
            return Err(Problem::OneTeam);
        }
        assert!(players.len() >= 2 && !humans.is_empty(), "a game to start");
        assert!(players.len() <= SLOTS, "a player a slot");
        assert!(team == 0 || players.iter().any(|s| s.team != team), "two sides at least");
        Ok(())
    }

    /// Every refusal Start shows, in the order `FUN_005c9d54` shows them, each its own message
    /// box over the one before: too few players or no human (one or the other); then one for
    /// each human after the first in a colour already taken (the colour loop runs whatever
    /// the first check found); and only when neither found anything, the team check. The last
    /// is the box on top. Empty when Start may go.
    pub fn refusals(&self) -> Vec<Problem> {
        let players: Vec<Slot> = self.playing().map(|(_, s)| s).collect();
        let mut found = Vec::new();
        if players.len() < 2 {
            found.push(Problem::OnePlayer);
        } else if !players.iter().any(|s| s.kind == Kind::Human) {
            found.push(Problem::NoHuman);
        }
        let mut seen = [false; COLOURS as usize];
        for slot in players.iter().filter(|s| s.kind == Kind::Human) {
            if core::mem::replace(&mut seen[usize::from(slot.colour)], true) {
                found.push(Problem::SameColour);
            }
        }
        let team = self.settings.slots[0].team;
        if found.is_empty() && team != 0 && players.iter().all(|s| s.team == team) {
            found.push(Problem::OneTeam);
        }
        assert!(found.len() <= SLOTS + 1, "a box a check at most");
        assert_eq!(found.first().copied(), self.check().err(), "the check's first");
        found
    }

    /// The starting epoch the game uses: the setting, or with the random epoch (14) one drawn
    /// as `EEGameState::CreateGame_0052599b` draws it, once the options are taken (00526909):
    /// a `URandom` built with seed 0 at `ebp-0x164` (005259c4) has its state word set to the
    /// map's seed (`DAT_0091977c+0x54`, the one the random map is generated from, 00526912 to
    /// 00526928), and `URandomIntegers::Generate(0, ending epoch)` (`+0x3e4`) gives the epoch,
    /// stored at the game state's `+0x3e8` **[sure: disassembled]**. The generator is its own,
    /// so the draw takes nothing from the map's.
    pub fn starting_epoch(&self) -> u8 {
        let s = &self.settings;
        let epoch = if s.epoch_start == RANDOM_EPOCH {
            game::agreed::drawn_epoch(s.seed, u32::from(s.epoch_end))
        } else {
            s.epoch_start
        };
        assert!(epoch < EPOCHS, "a real epoch");
        assert!(s.epoch_start == RANDOM_EPOCH || epoch == s.epoch_start, "as set");
        assert!(s.epoch_start != RANDOM_EPOCH || epoch <= s.epoch_end, "a draw within the end");
        epoch
    }
}

impl Settings {
    /// The settings as one command-line argument, for the game the menus start
    /// (`key=value` pairs joined by `;`, the slots as `kind.civilization.colour.team` joined by
    /// `/`, kinds `H`, `C` and `O`).
    pub fn encode(&self) -> String {
        let slots: Vec<String> = self
            .slots
            .iter()
            .map(|s| {
                let kind = match s.kind {
                    Kind::Human => 'H',
                    Kind::Computer => 'C',
                    Kind::Open => 'O',
                    Kind::Closed => 'X',
                    Kind::Observer => 'V',
                };
                format!("{kind}.{}.{}.{}", s.civilization, s.colour, s.team)
            })
            .collect();
        let unnamed = if self.extras.unnamed { "unnamed=1;" } else { "" };
        let encoded = format!(
            "{unnamed}map={};size={};start={};end={};resources={};victory={};wonders={};\
             population={};variant={};difficulty={};speed={};seed={};lobby={};slots={}",
            self.map_type,
            self.map_size,
            self.epoch_start,
            self.epoch_end,
            self.resources,
            u8::from(self.victory),
            self.wonders,
            self.population_limit,
            self.variant,
            self.difficulty,
            self.speed,
            self.seed,
            self.extras.encode(),
            slots.join("/")
        );
        assert!(encoded.len() < 1024, "a short argument");
        assert!(!encoded.contains(' '), "one word");
        assert_eq!(encoded.matches('/').count(), SLOTS - 1, "every slot");
        encoded
    }

    /// Settings from [`Settings::encode`]'s form, every value checked against its range.
    pub fn parse(text: &str) -> Result<Settings, String> {
        let bad = || format!("bad random map settings: {text}");
        if text.len() > 1024 {
            return Err(bad());
        }
        let mut fields = std::collections::BTreeMap::new();
        for pair in text.split(';').take(32) {
            let (key, value) = pair.split_once('=').ok_or_else(bad)?;
            fields.insert(key, value);
        }
        let number = |key: &str, most: u32| -> Result<u32, String> {
            let value: u32 = fields.get(key).ok_or_else(bad)?.parse().map_err(|_| bad())?;
            (value <= most).then_some(value).ok_or_else(bad)
        };
        let byte = |key: &str, most: u8| {
            number(key, u32::from(most)).map(|v| u8::try_from(v).expect("at most a byte's most"))
        };
        let slots = parse_slots(fields.get("slots").ok_or_else(bad)?).ok_or_else(bad)?;
        let settings = Settings {
            slots,
            map_type: u16::try_from(number("map", 255)?).map_err(|_| bad())?,
            map_size: byte("size", SIZES - 1)?,
            epoch_start: byte("start", RANDOM_EPOCH)?,
            epoch_end: byte("end", EPOCHS - 1)?,
            resources: byte("resources", 63)?,
            victory: number("victory", 1)? == 1,
            wonders: byte("wonders", game::victory::WONDERS_MAX)?,
            population_limit: number("population", 100_000)?,
            variant: byte("variant", 63)?,
            difficulty: byte("difficulty", DIFFICULTIES - 1)?,
            // Settings written before the speed was kept start at the lobby's default.
            speed: if fields.contains_key("speed") {
                byte("speed", SPEEDS - 1)?
            } else {
                SPEED_DEFAULT
            },
            seed: number("seed", u32::MAX)?,
            // Settings written before the lobby's other controls were kept have none set.
            extras: match fields.get("lobby") {
                Some(text) => {
                    let unnamed = fields.get("unnamed") == Some(&"1");
                    Extras { unnamed, ..Extras::parse(text).ok_or_else(bad)? }
                }
                None => Extras::default(),
            },
        };
        assert!(settings.epoch_end < EPOCHS && settings.map_size < SIZES, "checked ranges");
        assert!(settings.population_limit <= 100_000, "a checked limit");
        assert!(settings.slots.iter().all(|s| s.colour < COLOURS), "checked colours");
        Ok(settings)
    }
}

impl Settings {
    /// The lobby's other controls as [`Settings::encode`] writes them, for tests.
    #[cfg(test)]
    fn extras_text(&self) -> String {
        self.extras.encode()
    }
}

impl Default for Extras {
    /// The loader's defaults for the boxes (`notes/options.md` 5: Allow Custom Civs and Cheat
    /// Codes on, the rest off), the game type a random map and nothing chosen or ready.
    fn default() -> Extras {
        let mut checks = [false; crate::lobby_messages::CHECK_COUNT];
        checks[crate::lobby_messages::Check::TeamIslands.index()] = true;
        checks[crate::lobby_messages::Check::CheatCodes.index()] = true;
        Extras {
            game_type: 0,
            record_games: false,
            checks,
            citizens: [0; SLOTS],
            ready: [false; SLOTS],
            unnamed: false,
        }
    }
}

/// The lobby's option boxes on a command line (`--lobby-checks`): a digit a box, by
/// [`crate::lobby_messages::Check`]'s index.
pub fn checks_text(checks: [bool; crate::lobby_messages::CHECK_COUNT]) -> String {
    let text: String = checks.iter().map(|on| if *on { '1' } else { '0' }).collect();
    assert_eq!(text.len(), checks.len(), "a digit a box");
    assert_eq!(parse_checks(&text), Some(checks), "read back as written");
    text
}

/// What [`checks_text`] wrote; nothing when it is malformed.
pub fn parse_checks(text: &str) -> Option<[bool; crate::lobby_messages::CHECK_COUNT]> {
    let digits = text.as_bytes();
    if digits.len() != crate::lobby_messages::CHECK_COUNT
        || !digits.iter().all(|b| matches!(b, b'0' | b'1'))
    {
        return None;
    }
    Some(core::array::from_fn(|at| digits[at] == b'1'))
}

/// The world player each seat of `settings` plays (the playing seats in order are world
/// players 1, 2, ...), `None` for a seat that sits out.
pub fn world_player(settings: &Settings, seat: u8) -> Option<u8> {
    let slots = &settings.slots;
    let seat_slot = slots.get(usize::from(seat))?;
    // `CreateGame` (0052599b) numbers types 0, 1 and 2 in block order: an observer too.
    if !seat_slot.kind.seated() {
        return None;
    }
    let before = slots[..usize::from(seat)].iter().filter(|s| s.kind.seated()).count();
    let player = u8::try_from(before + 1).expect("a few players");
    assert!(player >= 1, "never the world's slot");
    assert!(usize::from(player) <= SLOTS, "a player a seat");
    Some(player)
}

/// The world players the people play, one bit each: every human seat's.
pub fn humans(settings: &Settings) -> u32 {
    let seats = 0..u8::try_from(SLOTS).expect("a few seats");
    let human = seats.filter(|s| settings.slots[usize::from(*s)].kind.person());
    let mask = human.filter_map(|s| world_player(settings, s)).fold(0u32, |m, p| m | (1 << p));
    assert_eq!(mask & 1, 0, "the world is nobody's");
    assert!(mask.count_ones() as usize <= SLOTS, "a person a seat at most");
    mask
}

impl Extras {
    /// `type.flags.c0,c1,...,c15.ready bits`, one word without separators; the flags are the
    /// Record Games box and then the five other check boxes, a bit each.
    fn encode(&self) -> String {
        let citizens: Vec<String> = self.citizens.iter().map(u8::to_string).collect();
        let ready: String = self.ready.iter().map(|r| if *r { '1' } else { '0' }).collect();
        let flags: String = std::iter::once(self.record_games)
            .chain(self.checks)
            .map(|on| if on { '1' } else { '0' })
            .collect();
        let text = format!("{}.{flags}.{}.{ready}", self.game_type, citizens.join(","));
        assert!(!text.contains([';', '/', ' ']), "one word, no separators");
        assert_eq!(ready.len(), SLOTS, "a flag a slot");
        text
    }

    fn parse(text: &str) -> Option<Extras> {
        let mut parts = text.split('.');
        let game_type: u8 = parts.next()?.parse().ok().filter(|t| *t < GAME_TYPES)?;
        let flags = parts.next()?;
        if flags.len() != 1 + crate::lobby_messages::CHECK_COUNT {
            return None;
        }
        let mut bits = flags.chars().map(|c| match c {
            '0' => Some(false),
            '1' => Some(true),
            _ => None,
        });
        let record_games = bits.next()??;
        let mut extras = Extras { game_type, record_games, ..Extras::default() };
        for check in &mut extras.checks {
            *check = bits.next()??;
        }
        let citizens: Vec<&str> = parts.next()?.split(',').collect();
        let ready = parts.next()?;
        let slots = citizens.len();
        if ![FORM_SLOTS, SLOTS].contains(&slots) || ready.len() != slots || parts.next().is_some() {
            return None;
        }
        for (slot, text) in citizens.iter().enumerate() {
            extras.citizens[slot] = text.parse().ok().filter(|c| *c <= CITIZENS_MAX)?;
        }
        for (slot, flag) in ready.chars().enumerate() {
            extras.ready[slot] = match flag {
                '0' => false,
                '1' => true,
                _ => return None,
            };
        }
        assert!(extras.citizens.iter().all(|c| *c <= CITIZENS_MAX), "checked");
        Some(extras)
    }
}

/// The slots of [`Settings::encode`]'s form, those past an older text's open; `None` when any is
/// malformed.
fn parse_slots(text: &str) -> Option<[Slot; SLOTS]> {
    let open = Slot { kind: Kind::Open, civilization: NO_CIVILIZATION, colour: 0, team: 0 };
    let mut slots = [open; SLOTS];
    let parts: Vec<&str> = text.split('/').take(SLOTS + 1).collect();
    if ![FORM_SLOTS, SLOTS].contains(&parts.len()) {
        return None;
    }
    for (slot, part) in slots.iter_mut().zip(parts) {
        let mut pieces = part.split('.');
        let kind = match pieces.next()? {
            "H" => Kind::Human,
            "C" => Kind::Computer,
            "O" => Kind::Open,
            "X" => Kind::Closed,
            "V" => Kind::Observer,
            _ => return None,
        };
        let mut next = || pieces.next()?.parse::<u8>().ok();
        let (civilization, colour, team) = (next()?, next()?, next()?);
        if colour >= COLOURS {
            return None;
        }
        *slot = Slot { kind, civilization, colour, team };
    }
    assert!(slots.iter().all(|s| s.colour < COLOURS), "checked");
    assert_eq!(slots.len(), SLOTS, "every slot");
    Some(slots)
}

#[cfg(test)]
mod tests {
    use super::{Choice, Choices, FORM_SLOTS, Kind, Problem, SLOTS, Settings, Setup};

    /// The lobby's other controls travel with the settings and come back as set; settings
    /// written without them read as unset, and a damaged word is refused.
    #[test]
    fn the_lobby_controls_travel_with_the_settings() {
        let mut setup = Setup::new(choices(), 3);
        setup.settings.extras.game_type = 2;
        setup.settings.extras.record_games = true;
        setup.set_check(crate::lobby_messages::Check::LockSpeed, true);
        assert!(setup.set_citizens(1, 20));
        assert!(!setup.set_citizens(1, 20), "no change the second time");
        setup.settings.extras.ready[0] = true;
        let text = setup.settings.encode();
        let back = Settings::parse(&text).unwrap();
        assert_eq!(back, setup.settings);
        assert_eq!(back.extras.citizens[1], 20);
        assert_eq!(
            back.extras.checks,
            [false, true, false, true, true],
            "lock speed over defaults"
        );
        assert!(back.extras.ready[0] && !back.extras.ready[1]);
        let old: Vec<&str> = text.split(';').filter(|p| !p.starts_with("lobby=")).collect();
        let old = Settings::parse(&old.join(";")).unwrap();
        assert_eq!(old.extras, super::Extras::default(), "unset when missing");
        for bad in
            ["3.0.0,0,0,0,0,0,0,0.00000000", "0.0.0,0,0.00000000", "0.0.0,0,0,0,0,0,0,21.00000000"]
        {
            let damaged = text.replacen(
                &format!("lobby={}", setup.settings.extras_text()),
                &format!("lobby={bad}"),
                1,
            );
            assert!(Settings::parse(&damaged).is_err(), "{bad}");
        }
    }

    fn choices() -> Choices {
        Choices {
            map_types: 7,
            resources: 5,
            variants: vec![1, 2],
            population: (50, 1200),
            population_default: 500,
            citizens: 5,
        }
    }

    /// The defaults: the person and one computer player, which start; the person's slot never
    /// changes hands, another cycles between a computer player and open, and opening the only
    /// other player leaves one player, which Start refuses.
    #[test]
    fn slots_change_and_start_checks_them() {
        let mut setup = Setup::new(choices(), 7);
        assert_eq!(setup.playing().count(), 2);
        assert!(!setup.cycle_kind(0), "the person's slot stays");
        assert_eq!(setup.settings.slots[0].kind, Kind::Human);
        assert!(setup.cycle_kind(1));
        assert_eq!(setup.settings.slots[1].kind, Kind::Open);
        assert_eq!(setup.check(), Err(Problem::OnePlayer));
        // A third slot joins as a computer player in a colour nobody has.
        assert!(setup.cycle_kind(2));
        assert_eq!(setup.settings.slots[2].kind, Kind::Computer);
        assert_ne!(setup.settings.slots[2].colour, setup.settings.slots[0].colour);
        assert_eq!(setup.check(), Ok(()));
        // Everyone on the person's team cannot start; one player elsewhere can.
        setup.cycle_team(0, true);
        setup.cycle_team(2, true);
        assert_eq!(setup.check(), Err(Problem::OneTeam));
        setup.cycle_team(2, true);
        assert_eq!(setup.check(), Ok(()));
        assert_eq!(setup.playing().map(|(s, _)| s).collect::<Vec<_>>(), [0, 2], "slot order");
    }

    /// Start's refusals stack as the original's boxes do: two humans in one colour beside a
    /// lone player give both boxes, the colour one on top; a third human in that colour adds a
    /// box of its own; the team check speaks only when nothing else did.
    #[test]
    fn start_refusals_stack_in_the_originals_order() {
        let mut setup = Setup::new(choices(), 1);
        assert!(setup.refusals().is_empty(), "the defaults start");
        setup.settings.slots[1].kind = Kind::Open;
        assert_eq!(setup.refusals(), [Problem::OnePlayer]);
        for slot in [1, 2] {
            setup.settings.slots[slot].kind = Kind::Human;
            setup.settings.slots[slot].colour = setup.settings.slots[0].colour;
        }
        assert_eq!(setup.refusals(), [Problem::SameColour, Problem::SameColour], "one each");
        setup.settings.slots[1].colour = 7;
        setup.settings.slots[2].colour = 8;
        for slot in [0, 1, 2] {
            setup.settings.slots[slot].team = 1;
        }
        assert_eq!(setup.refusals(), [Problem::OneTeam]);
        assert_eq!(Problem::OnePlayer.string_id(), 0x274f);
    }

    /// Colours wrap both ways over sixteen; teams wrap over none and four; nobody starts with a
    /// civilization.
    #[test]
    fn colours_and_teams_wrap() {
        let mut setup = Setup::new(choices(), 1);
        setup.step_colour(0, false);
        assert_eq!(setup.settings.slots[0].colour, 15, "below 0 is 15");
        setup.step_colour(0, true);
        assert_eq!(setup.settings.slots[0].colour, 0, "past 15 is 0");
        for _ in 0..5 {
            setup.cycle_team(1, true);
        }
        assert_eq!(setup.settings.slots[1].team, 0, "none, four teams, none again");
        let none = super::NO_CIVILIZATION;
        assert!(setup.settings.slots.iter().all(|s| s.civilization == none), "chosen in play");
    }

    /// The epochs: a starting epoch past the ending one raises it; the ending epoch's list runs
    /// from the start to the last; the random start lists them all and draws within them.
    #[test]
    fn epochs_keep_their_order() {
        let mut setup = Setup::new(choices(), 9);
        assert_eq!(setup.settings.epoch_start, super::RANDOM_EPOCH);
        setup.settings.epoch_end = 2;
        setup.set_epoch_start(5);
        assert_eq!(setup.settings.epoch_end, 5, "raised to the start");
        setup.cycle(Choice::EpochEnd, false);
        assert_eq!(setup.settings.epoch_end, 13, "before the start wraps to the last");
        setup.cycle(Choice::EpochEnd, true);
        assert_eq!(setup.settings.epoch_end, 5, "past the last wraps to the start");
        setup.set_epoch_start(super::RANDOM_EPOCH);
        setup.settings.epoch_end = 3;
        assert!(setup.starting_epoch() <= 3, "the random start within the ending epoch");
        // The draw is `Generate(0, end)` from a generator whose state is the map's seed.
        let mut drawn = rts_engine::random::Random::with_state(setup.settings.seed);
        let expected = u8::try_from(drawn.integer(0, 3)).unwrap();
        assert_eq!(setup.starting_epoch(), expected, "CreateGame's draw");
        setup.cycle(Choice::EpochStart, true);
        assert_eq!(setup.settings.epoch_start, 0, "past random is the first epoch");
    }

    /// The other options stay within their ranges: population in steps of 50 from 50 to 1200,
    /// wonders 0 to 6, sizes 0 to 5, variants among those listed.
    #[test]
    fn options_wrap_within_their_ranges() {
        let mut setup = Setup::new(choices(), 3);
        assert_eq!(setup.settings.population_limit, 500, "the lobby's default");
        setup.cycle(Choice::Population, true);
        assert_eq!(setup.settings.population_limit, 550);
        setup.settings.population_limit = 1200;
        setup.cycle(Choice::Population, true);
        assert_eq!(setup.settings.population_limit, 50, "past the most is the least");
        setup.settings.wonders = 6;
        setup.cycle(Choice::Wonders, true);
        assert_eq!(setup.settings.wonders, 0);
        setup.cycle(Choice::MapSize, false);
        assert_eq!(setup.settings.map_size, 0, "small back to tiny");
        assert_eq!(setup.settings.variant, 1, "the first listed");
        setup.cycle(Choice::Variant, true);
        assert_eq!(setup.settings.variant, 2);
        setup.cycle(Choice::Variant, true);
        assert_eq!(setup.settings.variant, 1, "only listed variants");
        setup.cycle(Choice::Resources, true);
        assert_eq!(setup.settings.resources, 0, "past the last resources");
    }

    /// The settings travel to the started game as one argument and come back unchanged; a
    /// value out of range is refused.
    #[test]
    fn settings_round_trip() {
        let mut setup = Setup::new(choices(), 12345);
        setup.cycle_kind(3);
        setup.step_colour(3, true);
        setup.cycle_team(3, true);
        setup.settings.victory = false;
        let text = setup.settings.encode();
        assert_eq!(Settings::parse(&text), Ok(setup.settings.clone()));
        assert!(Settings::parse(&text.replace("size=1", "size=9")).is_err(), "no size 9");
        assert!(Settings::parse("map=1").is_err(), "fields missing");
        // Eight slots alone, as settings were written before the others were kept: those are open.
        let (rest, slots) = text.split_once("lobby=").unwrap();
        let (_, slots) = slots.split_once(";slots=").unwrap();
        let eight: Vec<&str> = slots.split('/').take(FORM_SLOTS).collect();
        let older =
            format!("{rest}lobby=0.000000.5,5,5,5,5,5,5,5.00000000;slots={}", eight.join("/"));
        let read = Settings::parse(&older).unwrap();
        assert_eq!(read.slots[..FORM_SLOTS], setup.settings.slots[..FORM_SLOTS]);
        assert!(read.slots[FORM_SLOTS..].iter().all(|s| s.kind == Kind::Open), "nobody past them");
        assert_eq!(read.encode().matches('/').count(), SLOTS - 1, "written whole");
        assert!(Settings::parse(&older.replace("00000000;", "0000000;")).is_err(), "seven flags");
    }
}
