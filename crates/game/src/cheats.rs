//! Cheat codes (`EECheatCodes`, `notes/players.md` 11): the phrases a person types in the chat,
//! the message each sends, and what each does to the world.
//!
//! The chat's send button (`EEUIECESendMessage::ProcessEvent` 005c28d6), when the game allows
//! cheat codes (`EEWorld+0xb9a`, [`crate::world_options::WorldOptions::cheats_allowed`]), reads
//! the line through [`parse_chat`] (`FUN_00520a17`): a line ending in a number has it taken off
//! as the argument, the rest is lowered to small letters and looked up among the phrases
//! ([`CheatCodes::look_up`], `EECheatCodes::LookUp` 005209b6), and a code found is sent as
//! `EEMCheatCode` (0x85, `Action::Cheat`) before the line itself goes as chat. Every peer runs
//! the message (`EEMCheatCode::Execute` 004b4e6a) for the sender's player through
//! [`World::apply_cheat`] (`ApplyCheatCode_00520339`), which again does nothing unless the game
//! allows cheat codes.
//!
//! The phrases are the language library's strings 0x779e onward, registered with their codes by
//! `EECheatCodes::Init` (005205aa, [`PHRASES`]); the first two (kill a player's units, win) are
//! refused in a network game. Three codes act only on the peer whose person is the cheating
//! player, as the original reads its local player (`DAT_00918e84`): win and lose end the game
//! with victory on that peer and defeat on the others, and the whole map's sight is sent back
//! as that player's own `EEMMakeWorldVisible` (0x55). The world learns its local player from the
//! edge ([`World::set_local_player`]); a world with none (a replay, a tool) is no one's.

use crate::world::World;

/// The codes, as `ApplyCheatCode` switches on them.
pub const KILL_PLAYER_UNITS: u32 = 1;
pub const WIN: u32 = 2;
pub const REVEAL_MAP: u32 = 3;
pub const WORLD_VISIBLE: u32 = 4;
/// Codes 5 to 9 add 1000 of one resource (gold first); 11 adds 100,000 of each.
pub const ADD_GOLD: u32 = 5;
pub const ADD_ALL: u32 = 0x0b;
pub const ADVANCE_EPOCH: u32 = 0x0c;
pub const INSTANT_BUILD: u32 = 0x0d;
/// Codes 14 to 18 empty one resource (gold first); 20 empties each.
pub const CLEAR_GOLD: u32 = 0x0e;
pub const CLEAR_ALL: u32 = 0x14;
/// Everything at once: every resource, the map revealed and seen, instant building and every
/// upgrade bought.
pub const EVERYTHING: u32 = 0x15;
pub const MAX_UPGRADES: u32 = 0x16;
pub const LIST_CHEATS: u32 = 0x17;
pub const REFILL_MANA: u32 = 0x18;
pub const HEAL_UNITS: u32 = 0x19;
pub const LOSE: u32 = 0x1a;
pub const REFUEL_AIRCRAFT: u32 = 0x1b;

/// The stockpile slots (2 food, 3 wood, 4 stone, 5 gold, 6 iron) codes 5 to 9 add to, in code
/// order: gold, food, wood, stone, iron; and those codes 14 to 18 empty: gold, wood, food,
/// stone, iron.
const ADDED_RESOURCE: [usize; 5] = [5, 2, 3, 4, 6];
const CLEARED_RESOURCE: [usize; 5] = [5, 3, 2, 4, 6];
/// The order codes 11, 20 and 21 take each resource in: stone, gold, wood, food, then iron.
const EACH_RESOURCE: [usize; 5] = [4, 5, 3, 2, 6];
const SMALL_AMOUNT: i32 = 1000;
const LARGE_AMOUNT: i32 = 100_000;
/// Code 1 with a player number 10 or more past the players kills that player's units but
/// spares what the local player has selected.
const SPARING_OFFSET: u32 = 10;
/// The epochs the epoch cheat may reach: 1 to 13, the argument being one past the epoch.
const EPOCH_FIRST: u32 = 1;
const EPOCH_END: u32 = 14;

const _: () = assert!(EPOCH_END == crate::techs::EPOCH_COUNT as u32, "the fourteen epochs");
const _: () = assert!(ADDED_RESOURCE.len() == EACH_RESOURCE.len(), "the five resources");

/// Each phrase's string in the language library, its code, and whether a network game refuses
/// it (`EECheatCodes::Init` 005205aa, in its order; string 0x77a2 is registered twice, for
/// code 5 both times).
pub const PHRASES: [(u32, u32, bool); 26] = [
    (0x779e, KILL_PLAYER_UNITS, true),
    (0x779f, WIN, true),
    (0x77a0, REVEAL_MAP, false),
    (0x77a1, WORLD_VISIBLE, false),
    (0x77a2, ADD_GOLD, false),
    (0x77ab, 6, false),
    (0x77a3, 7, false),
    (0x77a2, ADD_GOLD, false),
    (0x77a4, 8, false),
    (0x77a5, 9, false),
    (0x77a7, ADD_ALL, false),
    (0x77a8, ADVANCE_EPOCH, false),
    (0x77a9, INSTANT_BUILD, false),
    (0x77ac, CLEAR_GOLD, false),
    (0x77ad, 0x0f, false),
    (0x77ae, 0x10, false),
    (0x77af, 0x11, false),
    (0x77b0, 0x12, false),
    (0x77b2, CLEAR_ALL, false),
    (0x77b3, EVERYTHING, false),
    (0x77b4, MAX_UPGRADES, false),
    (0x77b5, LIST_CHEATS, false),
    (0x77cb, REFILL_MANA, false),
    (0x77cc, HEAL_UNITS, false),
    (0x77cd, LOSE, false),
    (0x77ce, REFUEL_AIRCRAFT, false),
];

/// The chat log lines code 23 posts on every peer (`FUN_0051facd`): each the title string
/// 0x77cf, then five phrase strings joined by five spaces (`s__008a26c4`), posted with
/// `AddChatLogEntry_00661f79`. A slot of 0 is an empty string. The third line begins with the
/// second's first string again, as the function leaves that string unchanged **[sure: no load
/// of it]**.
pub const LIST_TITLE: u32 = 0x77cf;
pub const LIST_LINES: [[u32; 5]; 6] = [
    [0x779e, 0x779f, 0x77a0, 0x77a1, 0x77a2],
    [0x77ab, 0x77a3, 0x77a2, 0x77a4, 0x77a5],
    [0x77ab, 0x77a7, 0x77a8, 0x77a9, 0x77ac],
    [0x77ad, 0x77ae, 0x77af, 0x77b0, 0x77ac],
    [0x77b2, 0x77b3, 0x77b4, 0x77b5, 0],
    [0x77cb, 0x77cc, 0x77cd, 0x77ce, 0],
];
/// What joins a line's phrases.
pub const LIST_SEPARATOR: &[u8] = b"     ";

/// The most phrases the table keeps, and the longest phrase: a chat line's length.
pub const PHRASES_MAX: usize = 32;
pub const PHRASE_BYTES_MAX: usize = crate::chat::LINE_BYTES_MAX;

const _: () = assert!(PHRASES.len() <= PHRASES_MAX, "room for every phrase");

/// The phrases and their codes (`EECheatCodes`: a map from the lowered phrase to its code, and
/// one from each code to its network refusal).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheatCodes {
    phrases: [[u8; PHRASE_BYTES_MAX]; PHRASES_MAX],
    lengths: [u8; PHRASES_MAX],
    codes: [u32; PHRASES_MAX],
    refused_online: [bool; PHRASES_MAX],
    count: u8,
}

impl CheatCodes {
    pub const EMPTY: CheatCodes = CheatCodes {
        phrases: [[0; PHRASE_BYTES_MAX]; PHRASES_MAX],
        lengths: [0; PHRASES_MAX],
        codes: [0; PHRASES_MAX],
        refused_online: [false; PHRASES_MAX],
        count: 0,
    };

    /// Registers `phrase` for `code` (`EECheatCodes::AddCheatCode` 0051fa0c): lowered, it maps to
    /// the code unless already registered, and the code keeps the refusal it was first given
    /// (both maps' inserts keep an existing key). A phrase longer than a chat line, or one past
    /// the table's room, is not kept; whether it was.
    pub fn add(&mut self, phrase: &[u8], code: u32, refused_online: bool) -> bool {
        let count = usize::from(self.count);
        if phrase.len() > PHRASE_BYTES_MAX || count >= PHRASES_MAX {
            return false;
        }
        let mut lowered = [0u8; PHRASE_BYTES_MAX];
        lowered[..phrase.len()].copy_from_slice(phrase);
        lowered[..phrase.len()].make_ascii_lowercase();
        self.phrases[count] = lowered;
        self.lengths[count] = u8::try_from(phrase.len()).expect("a chat line's length");
        self.codes[count] = code;
        self.refused_online[count] = refused_online;
        self.count += 1;
        assert!(usize::from(self.count) <= PHRASES_MAX, "within the table");
        assert_eq!(self.codes[count], code, "kept");
        true
    }

    /// The code `text` names, 0 for none (`EECheatCodes::LookUp` 005209b6): the first phrase
    /// registered equal to it, refused in a network game when its code was first registered
    /// refused (or has no refusal, which cannot happen). `text` is compared as given; the chat
    /// lowers it first.
    pub fn look_up(&self, text: &[u8], networked: bool) -> u32 {
        let count = usize::from(self.count);
        let found =
            (0..count).find(|&at| self.phrases[at][..usize::from(self.lengths[at])] == *text);
        let Some(at) = found else { return 0 };
        let code = self.codes[at];
        if code == 0 {
            return 0;
        }
        let first = (0..count).find(|&c| self.codes[c] == code).expect("the code is registered");
        assert!(first <= at, "a code's first registration comes first");
        if self.refused_online[first] && networked {
            return 0;
        }
        assert_ne!(code, 0, "a code");
        code
    }
}

/// What a chat line asks besides being said (`FUN_00520a17`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Parsed {
    /// Nothing: a line that names no cheat.
    Nothing,
    /// A cheat code and its argument, for `EEMCheatCode` (0x85).
    Cheat { code: u32, argument: u32 },
    /// "goto X Y": the camera to the map point, through the map's tile at it (the interface's).
    Goto { x: f32, y: f32 },
    /// "find N" or "find P N": the camera to the unit of that id (`P × 2^24 + N`).
    Find { id: u32 },
}

/// Reads chat line `text` as the chat's send button does with cheats allowed (`FUN_00520a17`):
/// a line starting `goto` with three words is a map point, a line starting `find` with two or
/// three words a unit id, and any other line a cheat phrase. The phrase's last two characters
/// read as a number (`atoi`) give the argument; when that number is not 0, or the two
/// characters are " 0", they are cut off, and one more character with them when the number
/// is above 9 (unsigned), so "epoch 12" and "epoch 5" are both the phrase "epoch". The phrase,
/// lowered, is looked up ([`CheatCodes::look_up`]).
pub fn parse_chat(text: &[u8], codes: &CheatCodes, networked: bool) -> Parsed {
    if text.starts_with(b"goto") {
        let mut words = text.split(|b| *b == b' ').filter(|w| !w.is_empty());
        let (Some(_), Some(x), Some(y), None) =
            (words.next(), words.next(), words.next(), words.next())
        else {
            return Parsed::Nothing;
        };
        #[allow(clippy::cast_possible_truncation, reason = "atof's double stored as a float")]
        return Parsed::Goto { x: atof(x) as f32, y: atof(y) as f32 };
    }
    if text.starts_with(b"find") {
        return find(text);
    }
    let mut phrase = [0u8; PHRASE_BYTES_MAX];
    let length = text.len().min(PHRASE_BYTES_MAX);
    phrase[..length].copy_from_slice(&text[..length]);
    let mut kept = length;
    let mut argument = 0u32;
    if length > 1 {
        let tail = &phrase[length - 2..length];
        argument = u32::from_ne_bytes(atoi(tail).to_ne_bytes());
        if argument != 0 || tail == b" 0" {
            kept = length - 2;
            if argument > 9 && kept != 0 {
                kept -= 1;
            }
        }
    }
    phrase[..kept].make_ascii_lowercase();
    let code = codes.look_up(&phrase[..kept], networked);
    assert!(kept <= length, "only cut");
    assert!(length <= PHRASE_BYTES_MAX, "a chat line");
    if code == 0 { Parsed::Nothing } else { Parsed::Cheat { code, argument } }
}

/// "find N" or "find P N" (`FUN_00520a17`'s third branch): the id, unless it is −1.
fn find(text: &[u8]) -> Parsed {
    let words: [Option<&[u8]>; 4] = {
        let mut split = text.split(|b| *b == b' ').filter(|w| !w.is_empty());
        [split.next(), split.next(), split.next(), split.next()]
    };
    let id = match words {
        [Some(_), Some(n), None, _] => atoi(n),
        [Some(_), Some(p), Some(n), None] => atoi(n).wrapping_add(atoi(p).wrapping_mul(1 << 24)),
        _ => return Parsed::Nothing,
    };
    assert!(words[0].is_some(), "the command's own word");
    assert!(words[1].is_some(), "a number after it");
    if id == -1 {
        Parsed::Nothing
    } else {
        Parsed::Find { id: u32::from_ne_bytes(id.to_ne_bytes()) }
    }
}

/// The C library's `atoi`: spaces skipped, a sign, then the digits up to the first other byte,
/// wrapping as the original's `int` would on overflow **[port: the library's overflow is
/// undefined]**.
fn atoi(text: &[u8]) -> i32 {
    let start = text.iter().position(|b| !b" \t\n\r\x0b\x0c".contains(b)).unwrap_or(text.len());
    let rest = &text[start..];
    let (negative, digits) = match rest.first() {
        Some(b'-') => (true, &rest[1..]),
        Some(b'+') => (false, &rest[1..]),
        _ => (false, rest),
    };
    let mut value = 0i32;
    for digit in digits.iter().take_while(|b| b.is_ascii_digit()) {
        value = value.wrapping_mul(10).wrapping_add(i32::from(digit - b'0'));
    }
    assert!(start <= text.len(), "within the text");
    assert!(digits.len() <= text.len() - start, "the digits follow the spaces");
    if negative { value.wrapping_neg() } else { value }
}

/// The C library's `atof` for a plain decimal: spaces, a sign, digits, a point and digits
/// **[port: accumulated in `f64`, not correctly rounded for long inputs; the interface's]**.
fn atof(text: &[u8]) -> f64 {
    let start = text.iter().position(|b| !b" \t".contains(b)).unwrap_or(text.len());
    let rest = &text[start..];
    let (negative, digits) = match rest.first() {
        Some(b'-') => (true, &rest[1..]),
        Some(b'+') => (false, &rest[1..]),
        _ => (false, rest),
    };
    let (mut value, mut scale, mut fraction) = (0.0f64, 1.0f64, false);
    for &byte in digits.iter().take(PHRASE_BYTES_MAX) {
        match byte {
            b'0'..=b'9' if fraction => {
                scale /= 10.0;
                value += f64::from(byte - b'0') * scale;
            }
            b'0'..=b'9' => value = value * 10.0 + f64::from(byte - b'0'),
            b'.' if !fraction => fraction = true,
            _ => break,
        }
    }
    assert!(value >= 0.0, "digits only add");
    assert!(scale > 0.0 && scale <= 1.0, "a fraction's place");
    if negative { -value } else { value }
}

impl World<'_> {
    /// Tells the world which player the person at this peer plays (`DAT_00918e84`), for the
    /// cheats that read it; `None` (the start) for a world no person plays here.
    pub fn set_local_player(&mut self, player: Option<u8>) {
        assert!(player.is_none_or(|p| usize::from(p) < crate::world::PLAYER_COUNT_MAX));
        self.local_player = player;
        assert_eq!(self.local_player, player, "set as asked");
    }

    /// Whether `player` is the person's at this peer.
    fn is_local(&self, player: u8) -> bool {
        let local = self.local_player == Some(player);
        assert!(self.local_player.is_none_or(|p| usize::from(p) < crate::world::PLAYER_COUNT_MAX));
        assert!(!local || usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a slot");
        local
    }

    /// Whether `player` names a player of the game (the helpers' `param <= DAT_009183cc`,
    /// which also lets the count itself through to read past the table; the port refuses it).
    fn cheat_player(&self, player: u32) -> Option<u8> {
        let slot = u8::try_from(player).ok().filter(|p| *p < self.player_count())?;
        assert!(usize::from(slot) < crate::world::PLAYER_COUNT_MAX, "a slot");
        assert!(slot < self.player_count(), "in the game");
        self.player(slot).map(|_| slot)
    }

    /// `ApplyCheatCode_00520339`: cheat `code` for `player` with `argument`, when the game allows
    /// cheat codes (`EEWorld+0xb9a`); an unknown code does nothing.
    pub(crate) fn apply_cheat(&mut self, code: u32, player: u8, argument: u32) {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a sender in a slot");
        if self.options.cheats_allowed == 0 {
            return;
        }
        let who = u32::from(player);
        match code {
            KILL_PLAYER_UNITS => self.cheat_kill(argument),
            WIN => self.cheat_end(who, true),
            REVEAL_MAP => self.cheat_reveal(who),
            WORLD_VISIBLE => self.cheat_world_visible(who),
            ADD_GOLD..=9 => {
                let slot = ADDED_RESOURCE[crate::map::index(code - ADD_GOLD)];
                self.cheat_add(slot, who, SMALL_AMOUNT);
            }
            ADD_ALL => EACH_RESOURCE.into_iter().for_each(|s| self.cheat_add(s, who, LARGE_AMOUNT)),
            ADVANCE_EPOCH => self.cheat_epoch(argument.wrapping_sub(1), who),
            INSTANT_BUILD => self.cheat_instant_build(who),
            CLEAR_GOLD..=0x12 => {
                let slot = CLEARED_RESOURCE[crate::map::index(code - CLEAR_GOLD)];
                self.cheat_clear(slot, who);
            }
            CLEAR_ALL => EACH_RESOURCE.into_iter().for_each(|s| self.cheat_clear(s, who)),
            EVERYTHING => {
                EACH_RESOURCE.into_iter().for_each(|s| self.cheat_add(s, who, LARGE_AMOUNT));
                self.cheat_reveal(who);
                self.cheat_world_visible(who);
                self.cheat_instant_build(who);
                self.max_out_upgrades(who);
            }
            MAX_UPGRADES => self.max_out_upgrades(who),
            LIST_CHEATS => self.cheats_listed = self.cheats_listed.saturating_add(1),
            REFILL_MANA => self.cheat_refill_mana(who),
            HEAL_UNITS => self.cheat_heal(who),
            LOSE => self.cheat_end(who, false),
            REFUEL_AIRCRAFT => self.cheat_refuel(who),
            _ => {}
        }
        assert!(self.options.cheats_allowed != 0, "only with cheats allowed");
    }

    /// The tile the chat's `goto` or `find` line centres the camera on (`FUN_00520a17`), as the
    /// point `EECameraControl::CenterOn` (0051ec85) takes: the tile's integer coordinates as
    /// floats, no half added. `goto X Y` takes the tile under the point
    /// (`RTSMap::TileAtPosition_005185ca`: [`crate::closest_tile::closest_tile`], kept when
    /// it is a tile of the map); `find` the unit's tile (`FindUnitById_0053b889`, the unit's
    /// `+0x1c`, `+0x20`: its footprint's low corner). None for any other line, a point whose
    /// tile is off the map, an id the world does not hold, and a unit off the map, whose tile
    /// the original keeps as −10,000 and would centre on **[port]**.
    pub fn chat_camera_point(&self, parsed: Parsed) -> Option<(f32, f32)> {
        let (x, y) = match parsed {
            Parsed::Goto { x, y } => {
                let (x, y) = crate::closest_tile::closest_tile(self.map(), (x, y));
                let tile = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
                self.map().tile(tile.0, tile.1)?;
                tile
            }
            Parsed::Find { id } => {
                let unit = self.unit(id).filter(|u| !u.deleted && !u.held)?;
                let class = self.class_of(unit);
                let side = crate::contacts::footprint(class.unit_class, class.tile_size);
                unit.corner(u32::from(side))
            }
            Parsed::Nothing | Parsed::Cheat { .. } => return None,
        };
        assert!(x < self.map().side() && y < self.map().side(), "a tile of the map");
        #[allow(clippy::cast_precision_loss, reason = "a tile under 512")]
        let point = (x as f32, y as f32);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "under 512")]
        let back = (point.0 as u32, point.1 as u32);
        assert_eq!(back, (x, y), "a tile's corner, exactly");
        Some(point)
    }

    /// How many times code 23 asked every peer to list the phrases in its chat log since the
    /// interface last took them ([`LIST_LINES`]).
    pub fn take_cheats_listed(&mut self) -> u32 {
        let listed = core::mem::take(&mut self.cheats_listed);
        assert_eq!(self.cheats_listed, 0, "taken");
        listed
    }

    /// `CheatAddResource_0051faaa`: `amount` more of resource `slot` for `player`, through the
    /// player's slot 18 (004a0215, an `int` add, as a tribute's).
    fn cheat_add(&mut self, slot: usize, player: u32, amount: i32) {
        let Some(player) = self.cheat_player(player) else { return };
        assert!(slot < crate::world::STOCKPILE_SLOTS, "a resource slot");
        let held = &mut self.players[usize::from(player)].stockpile[slot];
        let before = *held;
        *held = held.wrapping_add(amount);
        assert_eq!(held.wrapping_sub(before), amount, "added");
        self.income_demand(player, slot, amount);
    }

    /// `CheatClearResource_00520ffc`: `player`'s stockpile of `slot` emptied (`+0xaf0`).
    fn cheat_clear(&mut self, slot: usize, player: u32) {
        let Some(player) = self.cheat_player(player) else { return };
        assert!(slot < crate::world::STOCKPILE_SLOTS, "a resource slot");
        self.players[usize::from(player)].stockpile[slot] = 0;
        assert_eq!(self.players[usize::from(player)].stockpile[slot], 0, "emptied");
    }

    /// `RevealMapForPlayer_00520d0d`: every tile of the map explored for `player`
    /// (`EEMap::MarkAllTilesExplored` 005190ae, as a computer player's first think).
    fn cheat_reveal(&mut self, player: u32) {
        let Some(player) = self.cheat_player(player) else { return };
        if player == 0 {
            return;
        }
        let marked = crate::computer::mark_all_explored(self, player);
        assert!(marked <= self.map().side() * self.map().side(), "tiles of the map");
        assert!(player != 0, "the world explores nothing");
    }

    /// `CheatMakeWorldVisible_00520e33`: on the cheating player's own peer only, its
    /// `EEMMakeWorldVisible` (0x55) sent as the person's input ([`crate::local_input`]), which
    /// every peer then runs ([`World::toggle_world_visible`]).
    fn cheat_world_visible(&mut self, player: u32) {
        let Some(player) = self.cheat_player(player) else { return };
        let before = self.local_inputs.len();
        if self.is_local(player) {
            self.post_world_visible();
        }
        assert!(self.local_inputs.len() >= before, "only sent");
        assert!(self.local_inputs.len() as usize <= crate::local_input::LOCAL_INPUTS_MAX);
    }

    /// `EEMMakeWorldVisible::Execute` (004b99db): `player`'s whole-map sight (`+0x465`) turned
    /// over. The local player's presentation refresh that follows (`FUN_005150f2`) is the
    /// interface's.
    pub(crate) fn toggle_world_visible(&mut self, player: u8) {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a sender in a slot");
        let before = self.sees_all(player);
        self.set_sees_all(player, !before);
        assert_ne!(self.sees_all(player), before, "turned over");
    }

    /// `CheatAdvanceEpoch_00520f3e`: `player`'s tech tree advanced to `epoch` when it is 1 to 13
    /// and above its current one (`EETechTree::AdvanceToEpoch` 005bc893); the chat's argument
    /// is one past the epoch.
    fn cheat_epoch(&mut self, epoch: u32, player: u32) {
        let Some(player) = self.cheat_player(player) else { return };
        let current = u32::from(self.player_state(player).epoch);
        if !(EPOCH_FIRST..EPOCH_END).contains(&epoch) || epoch <= current {
            return;
        }
        assert!(epoch > current && epoch < EPOCH_END, "a later epoch");
        let epoch = u8::try_from(epoch).expect("below 14");
        self.advance_to_epoch(player, epoch);
        assert!(self.player_state(player).epoch >= epoch, "advanced");
    }

    /// `CheatToggleInstantBuild_00520f75`: `player`'s instant-build flag (`+0xb41`) turned over.
    fn cheat_instant_build(&mut self, player: u32) {
        let Some(player) = self.cheat_player(player) else { return };
        assert!(self.player(player).is_some(), "a player of the game");
        let state = &mut self.players[usize::from(player)];
        let before = state.instant_build;
        state.instant_build = !before;
        assert_ne!(self.players[usize::from(player)].instant_build, before, "turned over");
    }

    /// `CheatWinGame_00520fca` (`victory`) and `CheatLoseGame_00520f98`: the game ends
    /// (`EEPhysics::EndGame_00545d2a`) with victory when the cheating player is this peer's
    /// person and won, or is not and lost; defeat otherwise.
    fn cheat_end(&mut self, player: u32, victory: bool) {
        let Some(player) = self.cheat_player(player) else { return };
        let local = self.is_local(player);
        assert!(self.player(player).is_some(), "a player of the game");
        self.end_game(local == victory);
        assert!(self.over, "ended");
    }

    /// `EEPhysics::EndGame_00545d2a`'s simulation: every player from 1 still in the game
    /// (`+0x467`) marked out with victory or defeat (`MarkPlayerOut_0052e2b7`,
    /// `SetGameResult_0055bcea`), and the game over. The walk stops at the players in use
    /// (`DAT_009183cc`), so a file's slots past them are left as they are. The campaign's
    /// progress and the session's stop are the edge's.
    pub(crate) fn end_game(&mut self, victory: bool) {
        let count = self.players_in_use();
        assert!(usize::from(count) <= crate::world::PLAYER_COUNT_MAX, "the players in use");
        for player in 1..count {
            if self.player(player).is_some() && !self.out(player) {
                self.conclude(player, if victory { 1 } else { 2 });
            }
        }
        self.over = true;
        assert!((1..count).all(|p| self.player(p).is_none() || self.out(p)), "everyone out");
    }

    /// `CheatKillPlayerUnits_005208fc`: every unit of player `argument` killed in its list's
    /// order; with `argument` 10 past a player, that player's units the local player has
    /// selected are spared (`+0x9bc`, `+0x9d8`). A simple unit's resource word (`+0x40`) is
    /// emptied first. A complex unit's `Kill` (005ed43f, slot 0x60) has no flags, so it is Dead
    /// (0x1773) at once and leaves no body. The port's kill takes a unit's hit points to 0
    /// first, as its death actions expect **[port]**.
    fn cheat_kill(&mut self, argument: u32) {
        let (target, spare) = match self.cheat_player(argument) {
            Some(slot) => (slot, false),
            None => match self.cheat_player(argument.wrapping_sub(SPARING_OFFSET)) {
                Some(slot) if argument >= u32::from(self.player_count()) => (slot, true),
                _ => return,
            },
        };
        assert!(!spare || argument >= SPARING_OFFSET, "ten past a player");
        assert!(self.player(target).is_some(), "a player of the game");
        let local_bit = self.local_player.map_or(0, |p| 1u32 << p);
        let mut killed = 0u32;
        // The list's order as the cheat finds it: a kill takes nobody off it before the tick's
        // end, so the next one still follows from the last.
        let mut next = self.owner_list(target).next();
        for _ in 0..self.unit_count {
            let Some(index) = next else { break };
            next = self.owner_list_after(index);
            let unit = self.units[crate::map::index(index)];
            // `Kill` (005ed46b) does nothing to a building left at exactly 0 (`Unit::spent`).
            if unit.owner != target || unit.deleted || !unit.alive || unit.signed_hit_points() == 0
            {
                continue;
            }
            let viewed = self.local_player.and_then(|p| self.viewed_unit(p)) == Some(unit.id);
            if spare && (viewed || unit.selected & local_bit != 0) {
                continue;
            }
            let complex = crate::units::is_complex(self.class_of(&unit), unit.class);
            let dying = &mut self.units[crate::map::index(index)];
            if !complex {
                dying.amount = 0;
            }
            dying.hit_points = 0;
            // A complex unit's `Kill` (005ed43f) is called with no flags: Dead (0x1773) at
            // once, no body and no death animation, aboard a transport or not.
            self.kill_as(index, crate::units::Killed::Gone);
            killed += 1;
        }
        assert!(killed <= self.unit_count, "each unit once");
    }

    /// `CheatHealPlayerUnits_00520da6`: every unit of `player` with hit points set to its
    /// class's maximum (stats `+0x144`, `SetHitPoints_00616f30`).
    fn cheat_heal(&mut self, player: u32) {
        let Some(player) = self.cheat_player(player) else { return };
        let mut touched = 0u32;
        for index in 0..self.unit_count {
            let unit = self.units[crate::map::index(index)];
            if unit.owner != player || unit.deleted || unit.hit_points == 0 {
                continue;
            }
            let maximum = self.kind(player, unit.class).hit_points;
            self.units[crate::map::index(index)].hit_points = maximum;
            touched += 1;
        }
        assert!(touched <= self.unit_count, "each unit once");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a slot");
    }

    /// `FUN_00520de3`: every complex unit of `player` with hit points whose mana countdown runs
    /// (`+0x2cc` above 0) has its mana (`+0x2d0`) set to its stats' maximum (`+0x148`).
    fn cheat_refill_mana(&mut self, player: u32) {
        let Some(player) = self.cheat_player(player) else { return };
        let mut touched = 0u32;
        for index in 0..self.unit_count {
            let unit = self.units[crate::map::index(index)];
            let listed = unit.owner == player && !unit.deleted && unit.hit_points > 0;
            if !listed || unit.mana_milliseconds <= 0 {
                continue;
            }
            if !crate::units::is_complex(self.class_of(&unit), unit.class) {
                continue;
            }
            let maximum = self.kind(player, unit.class).mana_maximum;
            self.units[crate::map::index(index)].mana = maximum;
            touched += 1;
        }
        assert!(touched <= self.unit_count, "each unit once");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a slot");
    }

    /// `FUN_00520d2e`: every complex unit of `player` with hit points whose stats give a flight
    /// time (`+0x130`) has its flight time left (`+0x28c`) filled. Before that, a unit with no
    /// flight time left has its "takes commands" byte (`+0x335`) set to 1 when it is neither 0
    /// nor 1. Every writer of a unit's `+0x335` stores 0 or 1 (the crash as fuel runs out,
    /// 00620122, clears it to 0; the others write a bool or copy another unit's), so the
    /// branch never changes a unit the game made, and an airplane that crashed stays as it was;
    /// only a hand-made scenario byte could reach it, and the port keeps no such byte.
    fn cheat_refuel(&mut self, player: u32) {
        let Some(player) = self.cheat_player(player) else { return };
        let mut touched = 0u32;
        for index in 0..self.unit_count {
            let unit = self.units[crate::map::index(index)];
            if unit.owner != player || unit.deleted || unit.hit_points == 0 {
                continue;
            }
            let flight = self.kind(player, unit.class).flight_milliseconds;
            if flight == 0 || !crate::units::is_complex(self.class_of(&unit), unit.class) {
                continue;
            }
            self.units[crate::map::index(index)].flight_milliseconds = flight;
            touched += 1;
        }
        assert!(touched <= self.unit_count, "each unit once");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a slot");
    }

    /// `MaxOutAllUpgrades_00520e8a`: for each class, each stat whose next level `player` could
    /// start (`CanStartUpgrade_00555954`, asked once) gains levels until one past the record's
    /// maximum (`ChangeUpgradeLevel_0055c0e0`, the stat's level counted from 1), whatever the
    /// points; then the class's upgrade queue is emptied unpaid (`FUN_00555c1a`).
    fn max_out_upgrades(&mut self, player: u32) {
        let Some(player) = self.cheat_player(player) else { return };
        let classes = u16::try_from(self.rules.classes.len()).expect("under CLASS_COUNT_MAX");
        assert!(self.player(player).is_some(), "a player of the game");
        for class in 0..classes {
            for stat in 0..u8::try_from(crate::upgrades::STATS).expect("sixteen") {
                if !self.upgrade_startable(player, class, stat) {
                    continue;
                }
                let kind = self.kind(player, class);
                let maximum = u32::from(self.upgrade_of(kind).maximum);
                let level = 1 + u32::from(kind.bought[usize::from(stat)]);
                for _ in 0..(maximum + 1).saturating_sub(level) {
                    self.apply_level(player, class, stat);
                }
                let bought = self.kind(player, class).bought[usize::from(stat)];
                assert!(u32::from(bought) >= maximum.min(u32::from(u8::MAX)), "to the maximum");
            }
            self.clear_upgrades(player, class);
        }
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a slot");
    }
}

#[cfg(test)]
mod tests {
    //! The cheat codes against `ApplyCheatCode_00520339` and its helpers, and the chat's reading
    //! of a line against `FUN_00520a17`, in a fixture world.
    extern crate std;
    use super::*;
    use crate::command::{Action, Command};
    use crate::world::tests::Fixture;

    fn codes() -> CheatCodes {
        let mut codes = CheatCodes::EMPTY;
        assert!(codes.add(b"Kill", KILL_PLAYER_UNITS, true));
        assert!(codes.add(b"epoch", ADVANCE_EPOCH, false));
        assert!(codes.add(b"rich", ADD_ALL, false));
        assert!(codes.add(b"EPOCH", INSTANT_BUILD, false));
        codes
    }

    /// Phrases are lowered as they are registered, the first registration of a phrase holds,
    /// and a code refused online is refused only in a network game.
    #[test]
    fn phrases_are_looked_up_lowered_and_refused_online() {
        let codes = codes();
        assert_eq!(codes.look_up(b"kill", false), KILL_PLAYER_UNITS);
        assert_eq!(codes.look_up(b"kill", true), 0, "refused in a network game");
        assert_eq!(codes.look_up(b"epoch", true), ADVANCE_EPOCH, "the first holds");
        assert_eq!(codes.look_up(b"Kill", false), 0, "the chat lowers, the lookup does not");
        assert_eq!(codes.look_up(b"none", false), 0);
        let mut full = CheatCodes::EMPTY;
        assert!(!full.add(&[b'a'; PHRASE_BYTES_MAX + 1], 1, false), "too long");
        for code in 0..PHRASES_MAX {
            assert!(full.add(b"x", u32::try_from(code).unwrap(), false));
        }
        assert!(!full.add(b"y", 2, false), "the table is full");
    }

    /// The chat takes a number in the last two characters as the argument and cuts it off,
    /// with the space before a number above 9; a line whose end is no number is the phrase
    /// whole; "goto" and "find" lines are the camera's.
    #[test]
    fn the_chat_reads_a_phrase_and_its_number() {
        let codes = codes();
        let cheat = |code, argument| Parsed::Cheat { code, argument };
        assert_eq!(parse_chat(b"Epoch 12", &codes, false), cheat(ADVANCE_EPOCH, 12));
        assert_eq!(parse_chat(b"epoch 5", &codes, false), cheat(ADVANCE_EPOCH, 5));
        assert_eq!(parse_chat(b"epoch 0", &codes, false), cheat(ADVANCE_EPOCH, 0));
        assert_eq!(parse_chat(b"RICH", &codes, false), cheat(ADD_ALL, 0));
        assert_eq!(parse_chat(b"epoch5", &codes, false), Parsed::Nothing, "no space, no phrase");
        assert_eq!(parse_chat(b"kill 3", &codes, true), Parsed::Nothing, "refused online");
        assert_eq!(parse_chat(b"hello", &codes, false), Parsed::Nothing);
        assert_eq!(parse_chat(b"goto 12.5 7", &codes, false), Parsed::Goto { x: 12.5, y: 7.0 });
        assert_eq!(parse_chat(b"goto 12", &codes, false), Parsed::Nothing, "three words");
        assert_eq!(parse_chat(b"find 2 40", &codes, false), Parsed::Find { id: (2 << 24) + 40 });
        assert_eq!(parse_chat(b"find -1", &codes, false), Parsed::Nothing, "no unit −1");
        assert_eq!(atoi(b" -42x"), -42);
    }

    fn cheat(world: &mut World<'_>, sequence: u32, code: u32, argument: u32) {
        let (tick, action) = (world.tick(), Action::Cheat { code, argument });
        world.submit(Command { tick, player: 1, sequence, action }).unwrap();
        world.step();
    }

    /// Codes 5 to 9 add 1000 of one resource, 11 adds 100,000 of each, 14 empties iron and 20
    /// every resource; with cheat codes not allowed, nothing happens.
    #[test]
    fn the_resource_cheats_add_and_empty() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        world.set_stockpile(1, [0, 0, 10, 20, 30, 40, 50]);
        cheat(&mut world, 0, ADD_GOLD, 0);
        cheat(&mut world, 1, 6, 0);
        assert_eq!(world.player(1).unwrap().stockpile, [0, 0, 1010, 20, 30, 1040, 50]);
        cheat(&mut world, 2, ADD_ALL, 0);
        assert_eq!(
            world.player(1).unwrap().stockpile[2..],
            [101_010, 100_020, 100_030, 101_040, 100_050]
        );
        cheat(&mut world, 3, CLEAR_GOLD, 0);
        assert_eq!(world.player(1).unwrap().stockpile[5], 0, "gold emptied");
        cheat(&mut world, 4, CLEAR_ALL, 0);
        assert_eq!(world.player(1).unwrap().stockpile, [0; crate::world::STOCKPILE_SLOTS]);
        world.options.cheats_allowed = 0;
        cheat(&mut world, 5, ADD_ALL, 0);
        assert_eq!(world.player(1).unwrap().stockpile, [0; crate::world::STOCKPILE_SLOTS]);
    }

    /// The epoch cheat's argument is one past the epoch: 4 reaches epoch 3, and an epoch at or
    /// below the current one, or past 13, is ignored; the epoch message advances one.
    #[test]
    fn the_epoch_cheat_reaches_the_epoch_before_its_number() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        cheat(&mut world, 0, ADVANCE_EPOCH, 4);
        assert_eq!(world.player(1).unwrap().epoch, 3);
        cheat(&mut world, 1, ADVANCE_EPOCH, 2);
        assert_eq!(world.player(1).unwrap().epoch, 3, "not backwards");
        cheat(&mut world, 2, ADVANCE_EPOCH, 15);
        assert_eq!(world.player(1).unwrap().epoch, 3, "past Nano");
    }

    /// Code 13 turns the instant-build flag over; code 4 sends the whole map's sight as the
    /// local player's input only on its own peer, and the message turns the flag over.
    #[test]
    fn the_flags_turn_over() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        cheat(&mut world, 0, INSTANT_BUILD, 0);
        assert!(world.player(1).unwrap().instant_build);
        cheat(&mut world, 1, WORLD_VISIBLE, 0);
        assert!(world.take_local_inputs().is_empty(), "nobody's peer sends");
        world.set_local_player(Some(1));
        cheat(&mut world, 2, WORLD_VISIBLE, 0);
        let sent = world.take_local_inputs();
        assert_eq!(sent.actions().collect::<std::vec::Vec<_>>(), [Action::ToggleWorldVisible]);
        let tick = world.tick();
        let action = Action::ToggleWorldVisible;
        world.submit(Command { tick, player: 1, sequence: 3, action }).unwrap();
        world.step();
        assert!(world.sees_all(1), "turned on");
        cheat(&mut world, 4, INSTANT_BUILD, 0);
        assert!(!world.player(1).unwrap().instant_build, "and off again");
    }

    /// The chat's `goto` centres on the tile under its point, a tile's corner with no half
    /// added, and nowhere for a point whose tile is off the map; `find` centres on the unit's
    /// tile, and nowhere for an id no unit holds (`FUN_00520a17`).
    #[test]
    fn goto_and_find_centre_on_a_tile() {
        let mut fixture = Fixture::new();
        let world = &mut fixture.world(3);
        let side = world.map().side();
        let goto = |x, y| Parsed::Goto { x, y };
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let middle = (side / 2) as f32;
        let centred = world.chat_camera_point(goto(middle + 0.7, middle + 0.2));
        assert_eq!(centred, Some((middle, middle)), "the tile under the point, its corner");
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let past = side as f32 + 40.0;
        let clamped = world.chat_camera_point(goto(past, 3.5));
        assert!(clamped.is_none_or(|(x, _)| x < past), "carried onto the map or refused");
        let unit = world.spawn(1, 1, 5.5, 4.25, Some(10)).unwrap();
        assert_eq!(world.chat_camera_point(Parsed::Find { id: unit }), Some((5.0, 4.0)));
        assert_eq!(world.chat_camera_point(Parsed::Find { id: unit + 1000 }), None, "no unit");
        let cheat = Parsed::Cheat { code: ADD_ALL, argument: 0 };
        assert_eq!(world.chat_camera_point(cheat), None, "a cheat moves no camera");
    }

    /// Code 1 kills every unit of the player its argument names, leaving no body, and spares
    /// the local player's selection when the argument is 10 past it; code 25 heals a player's
    /// units.
    #[test]
    fn the_unit_cheats_kill_and_heal() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let first = world.spawn(1, 1, 5.5, 5.5, Some(10)).unwrap();
        let second = world.spawn(1, 1, 7.5, 5.5, Some(10)).unwrap();
        cheat(&mut world, 0, HEAL_UNITS, 0);
        let maximum = world.kind(1, 1).hit_points;
        assert_eq!(world.unit(first).unwrap().hit_points, maximum, "healed");
        world.set_local_player(Some(1));
        let tick = world.tick();
        world
            .submit(Command {
                tick,
                player: 1,
                sequence: 1,
                action: Action::Select { unit: first },
            })
            .unwrap();
        world.step();
        cheat(&mut world, 2, KILL_PLAYER_UNITS, 11);
        assert!(world.unit(first).unwrap().alive, "selected, spared");
        let killed = world.unit(second).unwrap();
        assert!(!killed.alive, "killed");
        // `Kill` with no flags: Dead at once, no body (005ed43f's 0x1773).
        assert_eq!((killed.corpse, killed.action), (0, crate::death::DEAD), "no body");
        cheat(&mut world, 3, KILL_PLAYER_UNITS, 1);
        assert!(!world.unit(first).unwrap().alive, "no sparing");
    }

    /// Win ends the game with victory for everyone still in on the cheater's own peer, and
    /// with defeat on another's; lose the other way round.
    #[test]
    fn winning_and_losing_end_the_game_as_the_peer_sees_it() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut mine = fixture.world(3);
        mine.set_local_player(Some(1));
        cheat(&mut mine, 0, WIN, 0);
        assert!(mine.over());
        assert_eq!((mine.result_of(1), mine.result_of(2)), (1, 1), "victory here");
        let mut theirs = fixture.world(3);
        theirs.set_local_player(Some(2));
        cheat(&mut theirs, 0, WIN, 0);
        assert_eq!((theirs.result_of(1), theirs.result_of(2)), (2, 2), "defeat there");
        let mut lost = fixture.world(3);
        lost.set_local_player(Some(1));
        cheat(&mut lost, 0, LOSE, 0);
        assert_eq!(lost.result_of(1), 2, "the loser's own peer");
    }

    /// Code 22 buys every startable stat to one past the maximum, unpaid, and empties the
    /// class's queue.
    #[test]
    fn every_upgrade_is_bought_to_its_maximum() {
        let mut fixture = Fixture::new();
        fixture.classes[1].upgrade = 0;
        fixture.classes[1].tech_id = 9990;
        fixture.classes[1].hit_points = 50;
        fixture.techs.push(crate::techs::Tech { id: 9990, object: 1, ..Default::default() });
        let mut upgrade = crate::upgrades::Upgrade { maximum: 3, ..Default::default() };
        upgrade.increase[usize::from(crate::upgrades::HIT_POINTS)] = 0.1;
        fixture.upgrades = std::vec![upgrade];
        let mut world = fixture.world(3);
        world.set_stockpile(1, [0; crate::world::STOCKPILE_SLOTS]);
        cheat(&mut world, 0, MAX_UPGRADES, 0);
        assert_eq!(world.kind(1, 1).bought[usize::from(crate::upgrades::HIT_POINTS)], 3);
        assert_eq!(world.kind(1, 1).hit_points, 65, "three tenths of 50 more");
        assert_eq!(world.kind(1, 1).upgrade_queued, 0);
    }
}
