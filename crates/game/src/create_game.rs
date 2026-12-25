//! The lobby's players as `EEGameState::CreateGame` (0052599b) makes them for a game the
//! settings build rather than a file (`settings+0x3d8` 0, a random map, or 3): each player
//! block's seat in the world, its colour, the teams' stances and the spectators.
//!
//! The settings hold sixteen player blocks of 0x38 bytes (`notes/interface.md` 8): the type at
//! `+0`, the colour at `+0x24`, the team at `+0x28` (0 for none), the citizens at `+0x2c` and
//! the local flag at `+0x34`. CreateGame walks them three times **[sure]**:
//!
//! 1. Every block of type 1 (a person) marks its colour taken.
//! 2. In block order, every block of type 0 (a computer, an `EEComputerPlayer` named by string
//!    0x7621), 1 or 2 (a person) becomes the next world player from 1 (player 0 is the world,
//!    "World"). A person of type 1 keeps the block's colour; a computer and a type 2 take the
//!    first colour not taken at or past a cursor that moves one past each such pick, so the
//!    colours picked are not marked and a later person may share one. The local flag makes
//!    that seat the viewer (`state+0x4e0`). A type 2 is a spectator: it starts out of the game
//!    (`+0x467`, `Player::defeated`) with the whole map in sight (`+0x465`). Every seat takes
//!    the block's citizens (`+0xa6c`, the cap on starting land citizens), the starting
//!    resources preset (`+0xaf8`, `notes/economy.md` 1.3), and, but for a spectator or a
//!    campaign game (3), the custom civilization points (`EECivilization::SetPoints` with
//!    `dbworld` row 0x4c).
//! 3. Every seat that is not a spectator and has a team takes stance 0, allied
//!    (`EEPlayer::SetDiplomaticStanceToward` 0055b8e1 with 0), toward every other such seat of
//!    the same team. Everything else keeps the war `InitializeState_00557182` gives every pair.
//!
//! The random map then learns the viewer as its place among the players that are not out,
//! the world first ([`Seats::viewer_place`], CreateGame's vector at 00526557 for
//! `EERandomMap_cpp_0066d402`).
//!
//! Making a computer seat's player draws once from the synchronized generator **[sure]**:
//! `EEComputerPlayer`'s constructor (0042f57a) sets the AI's attributes (`FUN_00431697`:
//! `+0xd88` and `+0xd8c`, attribute 89, the first replenish's range in minutes) and reaches the
//! defense commander's constructor (00474556), which draws `RandomIntInRange(+0xd8c, +0xd88)`
//! (`FUN_005531c2`) and sets its next look (`+0x38`) to `(number + 5)·1000` milliseconds and
//! its first replenish (`+0x3c`) to that plus the minutes drawn. The draws come in block
//! order, before the world and the map exist; a person's seat (`EEHumanPlayer`, 004a018a)
//! draws nothing. The commander's update (00476428) only compares `+0x3c`; nothing else arms
//! it ([`World::construct_computer_players`], [`Constructed`]).
//!
//! **The rest, in the original's order** (0052599b, the settings path):
//!
//! 1. the speed from rows 0x51 and 0x52 (`crate::speed`);
//! 2. the world (`EEWorld`, 0x181748 bytes, `FUN_0051136a`) of the options' size
//!    (`GetMapDimensions` 00524e1f) and the players made, with the camera's start
//!    ([`camera_start`]: the middle of the diamond, `(w + h)·0.5 + 0.5` on both axes);
//! 3. the managers, none of which draws (their constructors and the 92 functions
//!    they reach, ten calls deep, call no generator): the scenario manager (0x23c, 0059f887),
//!    the 0x34 object of 004fad0a, the 0x10 one of 0053d016 and the environment manager
//!    (0x5c, 00523ffc, `crate::environment`);
//! 4. the network slots ([`network_slot`]: `+0x464` 0xff for the world, 0xfe for player 1, the
//!    host's; the rest keep the constructor's);
//! 5. for a random map (0), the generator (`EERandomMap_cpp_0066d402`) with the viewer's place
//!    ([`Seats::viewer_place`]), whose start replaces the camera's;
//! 6. the options' checked assignment (`FUN_00524b8f`, `crate::set_up`), the random starting
//!    epoch (`setup::Setup::starting_epoch`), and `+0x403` copied to the state's `+0x501`;
//! 7. for a campaign game (3), the `ScenDefault` scenario name.
//!
//! Before the managers, each player's chat target (`+0x9e0`) is cleared, and set when any
//! entry of its list at `+0x888` answers its slot 29 (`IsHuman`) true: the app's chat
//! audiences (`crate`'s caller) keep their own. The file path (types 1, 2 and 4) loads a
//! scenario (`data\Scenarios\`), a saved game (`data\Saved Games\`) or a campaign's
//! (`Campaigns\` and the archive's entry), whose people take the file's players in order
//! (`lockstep::original_host`); its failures show string 0x1bf0 or 0x1bf1.

use crate::world::{PLAYER_COUNT_MAX, World};

/// The lobby's player blocks.
pub const BLOCKS: usize = 16;
/// A block's type (`+0`): a computer player, a person, and a person who watches.
pub const COMPUTER: u8 = 0;
pub const PERSON: u8 = 1;
pub const SPECTATOR: u8 = 2;
/// The colours the lobby steps through (`EEUIELEIncChangeColor` wraps over 0 to 15).
pub const COLOURS: u8 = 16;

const _: () = assert!(BLOCKS < PLAYER_COUNT_MAX, "every block seats beside the world");
const _: () = assert!(COLOURS as usize == BLOCKS, "a colour a block");

/// One lobby player block, as far as CreateGame reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    /// `+0`: [`COMPUTER`], [`PERSON`], [`SPECTATOR`], 3 open, anything else closed.
    pub kind: u8,
    /// `+0x24`, below [`COLOURS`].
    pub colour: u8,
    /// `+0x28`, 0 for none.
    pub team: u8,
    /// `+0x2c`, the cap on starting land citizens.
    pub citizens: u32,
    /// `+0x34`: the block of the person at this machine.
    pub local: bool,
}

impl Block {
    /// An open slot, as `InitPlayerBlock_0052478b` makes one.
    pub const OPEN: Block = Block { kind: 3, colour: 0, team: 0, citizens: 0, local: false };

    /// Whether CreateGame makes a player of the block.
    pub fn seated(&self) -> bool {
        let seated = matches!(self.kind, COMPUTER | PERSON | SPECTATOR);
        assert!(!seated || self.kind <= SPECTATOR, "a seated type");
        seated
    }
}

/// A world player CreateGame made from a block.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seat {
    /// The block it came from.
    pub block: u8,
    pub kind: u8,
    pub colour: u8,
    pub team: u8,
    pub citizens: u32,
}

/// The world players of a lobby, from slot 1 in block order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seats {
    seats: [Seat; BLOCKS],
    count: u8,
    /// The viewer's world slot (`state+0x4e0`), when a person's block is local.
    pub viewer: Option<u8>,
}

impl Seats {
    /// The seats, world slot 1 first.
    pub fn seats(&self) -> &[Seat] {
        let seats = &self.seats[..usize::from(self.count)];
        assert!(seats.len() <= BLOCKS, "a seat a block at most");
        assert!(seats.windows(2).all(|w| w[0].block < w[1].block), "in block order");
        seats
    }

    /// The seat at world slot `slot`, from 1.
    pub fn at(&self, slot: u8) -> Option<&Seat> {
        let seat = self.seats().get(usize::from(slot.checked_sub(1)?));
        assert!(seat.is_none_or(|s| s.kind <= SPECTATOR), "a seated type");
        seat
    }

    /// Whether world slots `a` and `b` are allied by the lobby's teams: two different seats,
    /// neither a spectator, on the same team.
    pub fn allied(&self, a: u8, b: u8) -> bool {
        let (Some(first), Some(second)) = (self.at(a), self.at(b)) else { return false };
        let playing = |s: &Seat| s.kind != SPECTATOR && s.team != 0;
        let allied = a != b && playing(first) && playing(second) && first.team == second.team;
        assert!(!allied || first.block != second.block, "two seats");
        allied
    }

    /// The seats that play: every one but the spectators, which the generator gives no start.
    pub fn placed(&self) -> u8 {
        let playing = self.seats().iter().filter(|s| s.kind != SPECTATOR).count();
        let placed = u8::try_from(playing).expect("sixteen seats at most");
        assert!(placed <= self.count, "some of the seated");
        assert!(usize::from(placed) <= BLOCKS, "a seat a block at most");
        placed
    }

    /// The world slot of each of the generator's players (index 0 the world's): the seats that
    /// play, in slot order, so one after a spectator is handed a place below its slot.
    pub fn generator_owners(&self) -> [u8; PLAYER_COUNT_MAX] {
        let mut owners = [0u8; PLAYER_COUNT_MAX];
        let playing = (1u8..).zip(self.seats()).filter(|(_, s)| s.kind != SPECTATOR);
        for (owner, (slot, _)) in owners.iter_mut().skip(1).zip(playing) {
            *owner = slot;
        }
        assert_eq!(owners[0], 0, "the world's own");
        assert_eq!(owners.iter().filter(|o| **o != 0).count(), usize::from(self.placed()));
        owners
    }

    /// The viewer's place among the players that are not out, the world (slot 0) first: the
    /// index CreateGame hands the random map; `None` without a viewer or for a spectator.
    pub fn viewer_place(&self) -> Option<u32> {
        let viewer = self.viewer?;
        if self.at(viewer)?.kind == SPECTATOR {
            return None;
        }
        let before =
            self.seats()[..usize::from(viewer - 1)].iter().filter(|s| s.kind != SPECTATOR).count();
        let place = u32::try_from(before + 1).expect("a few seats");
        assert!(place >= 1, "after the world");
        assert!(place <= u32::from(viewer), "never past its slot");
        Some(place)
    }
}

/// The world players CreateGame makes from the lobby's blocks (steps 1 and 2 of the module).
pub fn seats(blocks: &[Block; BLOCKS]) -> Seats {
    let mut taken = [false; COLOURS as usize];
    for block in blocks.iter().filter(|b| b.kind == PERSON) {
        if let Some(mark) = taken.get_mut(usize::from(block.colour)) {
            *mark = true;
        }
    }
    let mut made = Seats { seats: [Seat::default(); BLOCKS], count: 0, viewer: None };
    let mut cursor = 0u8;
    for (index, block) in (0u8..).zip(blocks.iter()) {
        if !block.seated() {
            continue;
        }
        let colour = if block.kind == PERSON {
            block.colour
        } else {
            // The original's scan has no end; a lobby of sixteen never runs past the last
            // colour, and the port stops there **[port]**.
            while cursor < COLOURS - 1 && taken[usize::from(cursor)] {
                cursor += 1;
            }
            let picked = cursor;
            cursor = (cursor + 1).min(COLOURS - 1);
            picked
        };
        let seat =
            Seat { block: index, kind: block.kind, colour, team: block.team, ..Seat::default() };
        made.seats[usize::from(made.count)] = Seat { citizens: block.citizens, ..seat };
        made.count += 1;
        if block.local && block.kind != COMPUTER {
            made.viewer = Some(made.count);
        }
    }
    assert!(usize::from(made.count) <= BLOCKS, "a seat a block at most");
    assert!(made.viewer.is_none_or(|v| v >= 1 && v <= made.count), "a seat views");
    made
}

/// The defense commander's timers a computer player's constructor set (00474556), in game
/// milliseconds: its next look (`+0x38`) and its first replenish (`+0x3c`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Constructed {
    pub look_ms: u32,
    pub replenish_ms: u32,
}

/// Words the constructed timers take in a save: two per slot, a slot without them two zeros
/// (a look is never at 0: the world's slot draws none and a player's is `(number + 5)·1000`).
pub(crate) const CONSTRUCTED_WORDS: usize = 2 * PLAYER_COUNT_MAX;

/// The constructed timers as words.
pub(crate) fn constructed_words(
    made: &[Option<Constructed>; PLAYER_COUNT_MAX],
) -> [u32; CONSTRUCTED_WORDS] {
    let mut words = [0u32; CONSTRUCTED_WORDS];
    for (slot, chunk) in made.iter().zip(words.chunks_exact_mut(2)) {
        if let Some(made) = slot {
            (chunk[0], chunk[1]) = (made.look_ms, made.replenish_ms);
        }
    }
    assert!(made[0].is_none(), "the world is no computer player");
    assert!(words[..2] == [0, 0], "nothing in the world's slot");
    words
}

/// The constructed timers from [`constructed_words`]; `None` for a slot whose look is 0 with a
/// replenish set, a replenish before its look, or timers in the world's slot.
pub(crate) fn constructed_from_words(
    words: &[u32; CONSTRUCTED_WORDS],
) -> Option<[Option<Constructed>; PLAYER_COUNT_MAX]> {
    let mut made = [None; PLAYER_COUNT_MAX];
    for (slot, chunk) in made.iter_mut().zip(words.chunks_exact(2)) {
        match (chunk[0], chunk[1]) {
            (0, 0) => {}
            (look_ms, replenish_ms) if look_ms != 0 && replenish_ms >= look_ms => {
                *slot = Some(Constructed { look_ms, replenish_ms });
            }
            _ => return None,
        }
    }
    if made[0].is_some() {
        return None;
    }
    assert!(made.iter().flatten().all(|m| m.replenish_ms >= m.look_ms), "checked");
    assert_eq!(made.len() * 2, words.len(), "two words a slot");
    Some(made)
}

/// The first replenish's range in minutes, low and high, as the AI's set-up copies it from
/// attribute 89 (`FUN_00431697`: `+0xd8c` and `+0xd88`), negatives as 0 and a high below the
/// low raised to it, as `computer`'s timers read their ranges.
pub fn first_replenish(
    attributes: &[crate::computer::Attribute; crate::computer::ATTRIBUTE_COUNT],
) -> (u32, u32) {
    const FIRST_REPLENISH: usize = 89;
    let attribute = attributes[FIRST_REPLENISH];
    let low = u32::try_from(attribute.first.max(0)).unwrap_or(0);
    let high = u32::try_from(attribute.second.max(attribute.first).max(0)).unwrap_or(low);
    assert!(low <= high, "a range runs upward");
    assert!(i64::from(high) <= i64::from(attribute.first.max(attribute.second)).max(0), "kept");
    (low, high)
}

/// The network slot CreateGame gives world player `slot` (`+0x464`): 0xff the world's, 0xfe
/// player 1's (the host's own); the others keep their constructor's, `None` here.
pub fn network_slot(slot: u8) -> Option<u8> {
    let given = match slot {
        0 => Some(0xff),
        1 => Some(0xfe),
        _ => None,
    };
    assert!(usize::from(slot) < PLAYER_COUNT_MAX || given.is_none(), "a world slot");
    assert!(given.is_none_or(|g| g >= 0xfe), "the reserved slots");
    given
}

/// The camera's start CreateGame sets before any map does (`+0x414`, `+0x418`, `+0x41c`): the
/// diamond's middle, `(width + height)·0.5 + 0.5` (`DAT_00824ad0`) on both axes, at height 0,
/// the sum converted from a 64-bit integer as `fild` does. A random map's start replaces it.
pub fn camera_start(width: u32, height: u32) -> (f32, f32, f32) {
    const HALF: f32 = 0.5;
    #[allow(clippy::cast_precision_loss, reason = "fild of the 64-bit sum, then fst")]
    let sum = (u64::from(width) + u64::from(height)) as f32;
    let at = sum * HALF + HALF;
    assert!(at >= HALF, "on or past the corner");
    assert!(at.is_finite(), "a point");
    (at, at, 0.0)
}

impl World<'_> {
    /// CreateGame's construction of the computer seats' players (the module's first part):
    /// in slot order, each computer seat's defense commander draws its first replenish in
    /// minutes from `first_replenish` (attribute 89, low and high) and keeps its timers until
    /// the computer players start. People and spectators draw nothing. Run before the map's
    /// units are made, as CreateGame runs before the generator. Returns the draws made.
    pub fn construct_computer_players(
        &mut self,
        seats: &Seats,
        first_replenish: (u32, u32),
    ) -> u32 {
        let (low, high) = (first_replenish.0, first_replenish.1.max(first_replenish.0));
        let mut drawn = 0u32;
        for (slot, seat) in (1u8..).zip(seats.seats()) {
            if seat.kind != COMPUTER || self.player(slot).is_none() {
                continue;
            }
            let minutes = self.random_integer(low, high);
            let look_ms = (u32::from(slot) + 5) * 1000;
            let replenish_ms = look_ms.saturating_add(minutes.saturating_mul(60_000));
            let made = Constructed { look_ms, replenish_ms };
            self.computer_state.constructed[usize::from(slot)] = Some(made);
            drawn += 1;
        }
        assert!(drawn <= u32::from(seats.count), "a draw a computer seat at most");
        assert!(self.computer_state.constructed[0].is_none(), "the world is no computer");
        drawn
    }

    /// Step 3 of the module and the spectators: every pair of seats at war but those the teams
    /// ally, and each spectator out of the game with the whole map in sight. The world must
    /// hold a slot for every seat.
    pub fn seat_lobby(&mut self, seats: &Seats) {
        let count = u8::try_from(seats.seats().len()).expect("a few seats");
        assert!(usize::from(count) < PLAYER_COUNT_MAX, "a slot each beside the world's");
        assert!(count < self.player_count(), "the world holds every seat");
        for slot in 1..=count {
            for other in 1..=count {
                self.set_war(slot, other, slot != other && !seats.allied(slot, other));
            }
            if seats.at(slot).is_some_and(|s| s.kind == SPECTATOR) {
                self.player_state_mut(slot).defeated = true;
                self.set_sees_all(slot, true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::world::tests::Fixture;

    fn block(kind: u8, colour: u8, team: u8) -> Block {
        Block { kind, colour, team, citizens: 0, local: false }
    }

    /// Seats come in block order from slot 1, open and closed blocks skipped; a person keeps
    /// its colour, a computer and a spectator take the first colour no person holds past the
    /// cursor, which moves one past each pick, so a computer can take a colour a later
    /// computer would not and two seats may share one; the local person is the viewer.
    #[test]
    fn blocks_take_seats_and_colours_in_order() {
        let mut blocks = [Block::OPEN; BLOCKS];
        blocks[0] = Block { local: true, ..block(PERSON, 1, 0) };
        blocks[1] = block(COMPUTER, 9, 0);
        blocks[2] = block(4, 5, 0);
        blocks[3] = block(COMPUTER, 9, 0);
        blocks[4] = block(PERSON, 3, 0);
        blocks[5] = block(SPECTATOR, 0, 2);
        let made = seats(&blocks);
        let colours: [u8; 5] = core::array::from_fn(|i| made.seats()[i].colour);
        assert_eq!(colours, [1, 0, 2, 3, 4], "0 free, 1 taken, 2 free, 3 taken, 4 free");
        let from: [u8; 5] = core::array::from_fn(|i| made.seats()[i].block);
        assert_eq!(from, [0, 1, 3, 4, 5], "the closed block makes none");
        assert_eq!(made.viewer, Some(1));
        assert_eq!(made.viewer_place(), Some(1), "after the world");
        assert_eq!(made.at(5).map(|s| s.kind), Some(SPECTATOR));
        assert_eq!(made.at(6), None);
    }

    /// CreateGame's computer seats draw once each, in slot order, as their defense commanders
    /// are constructed (00474556: `RandomIntInRange(+0xd8c, +0xd88)`), and keep the look at
    /// `(number + 5)·1000` and the replenish that plus the minutes drawn; a person draws
    /// nothing. The timers survive a save's words, and the computer players take them on
    /// their first step, so the first replenish draws nothing more.
    #[test]
    fn computer_seats_draw_their_first_replenish_as_they_are_made() {
        use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
        let mut blocks = [Block::OPEN; BLOCKS];
        blocks[0] = Block { local: true, ..block(PERSON, 1, 0) };
        blocks[1] = block(COMPUTER, 0, 0);
        blocks[2] = block(COMPUTER, 0, 0);
        let made = seats(&blocks);
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(5);
        let mut random = rts_engine::random::Random::with_state(world.random_state());
        assert_eq!(world.construct_computer_players(&made, (2, 4)), 2, "two computers");
        let minutes: [i32; 2] = core::array::from_fn(|_| random.integer_stored(2, 4));
        assert_eq!(world.random_state(), random.state(), "a draw each, nothing more");
        let constructed = world.computer_state.constructed;
        assert!(constructed[1].is_none(), "the person draws nothing");
        for (slot, minutes) in [2usize, 3].into_iter().zip(minutes) {
            let look_ms = u32::try_from(slot + 5).unwrap() * 1000;
            let replenish_ms = look_ms + u32::try_from(minutes).unwrap() * 60_000;
            assert_eq!(constructed[slot], Some(Constructed { look_ms, replenish_ms }), "{slot}");
        }
        let words = constructed_words(&constructed);
        assert_eq!(constructed_from_words(&words), Some(constructed), "saved");
        let mut bad = words;
        bad[5] = 1;
        assert_eq!(constructed_from_words(&bad), None, "a replenish before its look");
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let computers = Computers::new(&world, 0b1100, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        let computer = world.computer_state.players[2].expect("started");
        let made = constructed[2].unwrap();
        assert_eq!((computer.defense_ms, computer.replenish_ms), (made.look_ms, made.replenish_ms));
        assert!(world.computer_state.constructed.iter().all(Option::is_none), "let go");
    }

    /// The reserved network slots, the camera's start and attribute 89's range as read.
    #[test]
    fn network_slots_camera_and_the_replenish_range() {
        assert_eq!(
            (network_slot(0), network_slot(1), network_slot(2)),
            (Some(0xff), Some(0xfe), None)
        );
        assert_eq!(camera_start(144, 144), (144.5, 144.5, 0.0), "the diamond's middle");
        assert_eq!(camera_start(0, 0), (0.5, 0.5, 0.0));
        let mut attributes =
            [crate::computer::Attribute::default(); crate::computer::ATTRIBUTE_COUNT];
        attributes[89] = crate::computer::Attribute { first: 3, second: 1, third: 0.0 };
        assert_eq!(first_replenish(&attributes), (3, 3), "the high raised to the low");
        attributes[89] = crate::computer::Attribute { first: -2, second: 5, third: 0.0 };
        assert_eq!(first_replenish(&attributes), (0, 5), "no negative minutes");
    }

    /// A lobby game's seats and the world's slot are enemies both ways from its first tick, as
    /// NeoEE's saves of `neoee-29` and `neoee-31` hold them (stances 1 toward and from slot 0):
    /// `EEWorld::SetUpGame` (0052e7c8) forms the teams of a game whose record lists none
    /// (`FUN_0052df23`), which declares the world hostile (0052e03d to 0052e08c), and the port
    /// forms them before the first commands. Teammates stay at peace, so a shot stops on a
    /// tree (`FindReplacementTargetNearOldTarget_0061f6a4`) but not on an ally.
    #[test]
    fn a_lobby_game_is_at_war_with_the_world_from_its_first_tick() {
        let mut blocks = [Block::OPEN; BLOCKS];
        blocks[0] = Block { local: true, ..block(PERSON, 0, 1) };
        blocks[1] = block(COMPUTER, 0, 1);
        blocks[2] = block(COMPUTER, 0, 0);
        let made = seats(&blocks);
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(5);
        world.seat_lobby(&made);
        world.begin_commands(&mut |_| {});
        for seat in 1..4 {
            assert!(world.at_war(seat, 0), "seat {seat} toward the world");
            assert!(world.at_war(0, seat), "the world toward seat {seat}");
        }
        assert!(!world.at_war(1, 2) && !world.at_war(2, 1), "teammates at peace");
        assert!(world.at_war(1, 3) && world.at_war(3, 2), "the rest at war");
    }

    /// Teams ally their seats both ways, a spectator allies no one though its block names a
    /// team, team 0 is none, and the viewer's place counts only the players that are not out.
    #[test]
    fn teams_ally_and_spectators_watch() {
        let mut blocks = [Block::OPEN; BLOCKS];
        blocks[0] = block(SPECTATOR, 0, 1);
        blocks[1] = block(COMPUTER, 0, 1);
        blocks[2] = Block { local: true, ..block(PERSON, 6, 1) };
        blocks[3] = block(COMPUTER, 0, 0);
        blocks[4] = block(COMPUTER, 0, 0);
        let made = seats(&blocks);
        assert!(made.allied(2, 3) && made.allied(3, 2), "one team");
        assert!(!made.allied(1, 2), "a spectator allies no one");
        assert!(!made.allied(4, 5), "no team is no team");
        assert!(!made.allied(2, 2), "not itself");
        assert_eq!(made.viewer_place(), Some(2), "the spectator is not counted");
        // The world part on the fixture's four slots: a spectator and two teammates.
        let mut three = [Block::OPEN; BLOCKS];
        three[..3].copy_from_slice(&blocks[..3]);
        let made = seats(&three);
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(5);
        world.set_population_limit(500);
        world.seat_lobby(&made);
        // The limit is shared by the two who play (0053b728, 00556a76), whoever leaves later.
        assert_eq!(world.population_even_share(), 250, "the spectator has no share");
        world.resign(3);
        assert_eq!(world.population_even_share(), 250, "shared out once");
        // Loaded after the leave, it is shared out again without whoever left, until they are
        // back; a spectator has none either way, and a loser keeps a share.
        let mut bytes = std::vec![0u8; 4 << 20];
        let length = crate::save::save(&world, &mut bytes).expect("room") as usize;
        crate::save::load(&mut world, &bytes[..length]).expect("read back");
        assert_eq!(world.population_even_share(), 500, "one is left to share it");
        world.come_back(3);
        assert_eq!(world.population_even_share(), 250, "back in");
        world.resign(3);
        world.player_state_mut(3).lost = true;
        world.count_for_shares();
        assert_eq!(world.population_even_share(), 250, "a result keeps the share");
        world.player_state_mut(3).lost = false;
        assert!(!world.at_war(2, 3) && !world.at_war(3, 2), "allied");
        assert!(world.at_war(1, 2) && world.at_war(3, 1), "the spectator at war");
        assert!(world.player(1).is_some_and(|p| p.defeated), "the spectator is out");
        assert!(world.sees_all(1) && !world.sees_all(2), "and sees the whole map");
    }
}
