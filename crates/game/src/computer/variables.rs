//! The scenario's Set AI Variable effect (AI kind 5, `TriggerEffectSetAIVariable` 005b0581,
//! `notes/computer_players.md` 6.1), and what it leaves on each computer player.
//!
//! The original copies every `dbcpbehavior` attribute it uses into fields of the
//! `EEComputerPlayer` when the player is made (`Initialize` 00431697): some as the table holds
//! them, some converted (minutes to milliseconds, a square root, a hundredth, `_ftol` of the
//! float). The effect then writes those fields from its own three values: two integers
//! (`+0x114`, `+0x118`) and a float (`+0x110`), its switch case the attribute id (`+0xe8`).
//! The port derives the fields from the attributes where it reads them, so an effect is kept
//! here, per player, as the attribute slots it changes ([`Override`]): the computer players
//! read their attributes through it ([`Variables::apply`]). Where the effect writes a field
//! in a form the port's derivation cannot reach (the raw minutes the loader multiplies by
//! 60000, the raw drop-off distance the loader roots), it is kept as the field itself
//! ([`Direct`]).
//!
//! What the switch writes, read in the disassembly (005b0581..005b133d) **[sure]**, with the
//! original's oddities kept: case 2 sets the difficulty (`+0xba4`), not attribute 2; case 12
//! writes its two weights to the one field `+0xc64`, so the second integer wins; cases 29 and
//! 96 both write attribute 29's modifier (`+0xd60`, `+0xd64`); cases 54 and 110 both write
//! `+0xbd0`, attribute 110's, so attribute 54 cannot be set; case 19 sets the first attack's
//! bounds (`+0xd24`, `+0xd20`) and case 21 the later attacks' (`+0xcf8`, `+0xcf4`), which the
//! loader fills from attribute 19 alike. Cases with no `case` (3, 17, 24, 92 to 94, 101, 107,
//! 117) do nothing. Case 6 re-times the next attack (`SetNextAttackTime` 0043dd2f at the
//! effect's time), which needs the computer players' attributes, so it is posted to them and
//! made there and then with the kit they lend (`World::retime_attacks`), its draw where the
//! original makes it; only before their first step does it wait for that. The building cases 30 to 42 also append a copy of
//! the effect to the scenario's effect list (`RecordEffectCopy_0059fe04`), which the
//! port keeps too (`crate::triggers::extra`).

use super::{ATTRIBUTE_COUNT, Attribute, Difficulty};
use crate::scalar::X87;
use crate::world::PLAYER_COUNT_MAX;

/// The overrides one player keeps: one for every key, since a file's tuning may differ from the
/// table installed in all of them (`super::file_tuning`).
pub const OVERRIDES_MAX: usize = KEYS as usize;
/// Override keys past the attribute ids, for fields the attributes cannot express.
const LATER_BOUNDS: u8 = 128;
const DROP_DISTANCE: u8 = 129;
const REPLENISH_MS: u8 = 130;
const TOWN_GUARD_MS: u8 = 131;
const PLAN_SECONDS: u8 = 132;
const SIEGE_SHARE: u8 = 133;
const DEATHMATCH_FREQUENCY: u8 = 134;
const DEATHMATCH_INITIAL: u8 = 135;
const AID_DEATHMATCH_MS: u8 = 136;
const REPLENISH_DEATHMATCH_MS: u8 = 137;
const KEYS: u8 = 138;
/// The slots of an override's mask.
const FIRST: u8 = 1;
const SECOND: u8 = 2;
const THIRD: u8 = 4;
/// Beside the slots: what a file's record holds of a building's numbers, which nothing plays by
/// ([`Variables::put_slot`]).
const RECORD: u8 = 8;

const _: () = assert!(ATTRIBUTE_COUNT == LATER_BOUNDS as usize, "the special keys follow");
const _: () = assert!(OVERRIDES_MAX < 256, "a count in a byte");

/// One change an effect made: the attribute (or special field, past the ids) it names, the
/// slots it set, and their values as words (the first two integers, the third a float's bits).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Override {
    pub key: u8,
    pub mask: u8,
    pub words: [u32; 3],
}

impl Override {
    const EMPTY: Override = Override { key: 0, mask: 0, words: [0; 3] };
}

/// The fields the attributes cannot express, as the effect left them (`None`: as the loader
/// derived them). Per difficulty where the original keeps a field per difficulty.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Direct {
    /// The later attacks' bounds in minutes (`+0xcf8`, `+0xcf4`; case 21).
    pub later_bounds: Option<(i32, i32)>,
    /// The drop-off distance in tiles, unrooted (`+0xe10`; case 14).
    pub drop_distance: Option<i32>,
    /// The replenish and town-guard intervals in milliseconds (`+0xeb0..+0xeb8` and
    /// `+0xe98..+0xea0`; cases 88 and 114 write the minutes the loader would multiply).
    pub replenish_ms: Option<[i32; 3]>,
    pub town_guard_ms: Option<[i32; 3]>,
    /// The same two in a deathmatch (`+0xebc..+0xec4` and `+0xea4..+0xeac`; cases 116 and 115
    /// write the minutes the loader would multiply).
    pub replenish_deathmatch_ms: Option<[i32; 3]>,
    pub town_guard_deathmatch_ms: Option<[i32; 3]>,
    /// The plan interval in seconds, a float (`+0xc5c`; case 68).
    pub plan_seconds: Option<f32>,
    /// The siege share as written, not a hundredth of it (`+0xc3c`; case 119).
    pub siege_share: Option<f32>,
    /// The deathmatch attack scales by difficulty (`+0xc74..` and `+0xc80..`; cases 122 and
    /// 123 write the difficulty's slot, unscaled).
    pub deathmatch_frequency: [Option<f32>; 3],
    pub deathmatch_initial: [Option<f32>; 3],
    /// Whether case 4 wrote attribute 4's float: the effect stores `_ftol` of the minutes times
    /// 60000 (005b06aa), where the loader truncates the minutes before multiplying (00431780).
    pub assist_scaled: bool,
}

/// The effect's three values: the two integers and the float.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Values {
    pub first: i32,
    pub second: i32,
    pub float: f32,
}

/// What Set AI Variable left on every player, and the attack re-timings it posted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Variables {
    overrides: [[Override; OVERRIDES_MAX]; PLAYER_COUNT_MAX],
    counts: [u8; PLAYER_COUNT_MAX],
    /// The difficulty case 2 wrote (`+0xba4`), any integer.
    difficulty: [Option<i32>; PLAYER_COUNT_MAX],
    /// A bit per player whose next attack case 6 asked to re-time, and the game time it asked
    /// at (`DAT_00919774 + 0xd0`).
    retimes: u32,
    retime_ms: [u32; PLAYER_COUNT_MAX],
    /// Overrides dropped for want of room (not saved).
    pub dropped: u32,
}

impl Default for Variables {
    fn default() -> Variables {
        Variables::EMPTY
    }
}

/// `max` and `min` of the two integers, as the cases that store a range compute them.
fn ordered(values: Values) -> (i32, i32) {
    let low = values.first.min(values.second);
    let high = values.first.max(values.second);
    assert!(low <= high, "ordered");
    assert!(low == values.first || low == values.second, "one of the two");
    (low, high)
}

/// A word's bits, as the original keeps a signed field.
fn word(value: i32) -> u32 {
    let bits = u32::from_ne_bytes(value.to_ne_bytes());
    assert_eq!(bits.to_ne_bytes(), value.to_ne_bytes(), "the same bits");
    bits
}

fn signed(value: u32) -> i32 {
    let number = i32::from_ne_bytes(value.to_ne_bytes());
    assert_eq!(number.to_ne_bytes(), value.to_ne_bytes(), "the same bits");
    number
}

/// The difficulty a raw `+0xba4` reads as: 0 easy, 1 medium, 2 hard, else [`Difficulty::Other`].
/// Read 2026-12-03: the field is written by the setup from
/// the game's difficulty (004316a7, 0 to 2), by the player-attribute effect (005ac97b, which
/// caps a set at 2 but lets a negative through; its add, 005ac986, clamps to 0..2) and by this
/// case 2 (005b0679, unclamped). So a value outside 0..2 comes only from a trigger, and there
/// the original's readers differ **[sure, read 2026-12-25]**: those that ask for 0 and then for 2
/// take it for medium (0043103f, 0043106b, 00431163, the modifiers 00430feb, 00431015, 004310f9
/// and 0043118f, the catch-up 00431533, the fewest buildings 0046cd18, the explorers' stance
/// 0047b395), those that ask for 0 and then for 1 for hard (0043de7c, 004759ce, 004775f3,
/// 004779fa, 004808d5, 0048098a); the deathmatch scales
/// (00431097, 004310c8) answer 1.0 and the island timer (004311f0) 60,000; a wonder's answers
/// (004725e1, 004729e3) take no sub-group and draw nothing, and a deathmatch's first forces
/// (00474534) find no class.
pub fn difficulty_of(raw: i32) -> Difficulty {
    let difficulty = match raw {
        0 => Difficulty::Easy,
        1 => Difficulty::Medium,
        2 => Difficulty::Hard,
        _ => Difficulty::Other,
    };
    assert_eq!((0..=2).contains(&raw), difficulty != Difficulty::Other, "the game's three");
    difficulty
}

/// The slot a per-difficulty setter writes (`SetIslandExpansionTimer` 0043f4b4 and the two
/// deathmatch setters 0043f442, 0043f47b: 0, 1 or 2, else nothing).
fn slot_of(raw: i32) -> Option<u8> {
    let slot = u8::try_from(raw).ok().filter(|s| *s < 3);
    assert!(slot.is_none_or(|s| s < 3), "three slots");
    slot
}

impl Variables {
    #[allow(clippy::large_stack_arrays, reason = "a constant, built once a world")]
    pub const EMPTY: Variables = Variables {
        overrides: [[Override::EMPTY; OVERRIDES_MAX]; PLAYER_COUNT_MAX],
        counts: [0; PLAYER_COUNT_MAX],
        difficulty: [None; PLAYER_COUNT_MAX],
        retimes: 0,
        retime_ms: [0; PLAYER_COUNT_MAX],
        dropped: 0,
    };

    /// What decides later play (`crate::world::fields`): each player's overrides up to their
    /// count, its difficulty and the re-timings posted. `dropped` is a report alone.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Variables { overrides, counts, difficulty, retimes, retime_ms, dropped: _ } = self;
        let set = overrides.iter().zip(counts).map(|(set, count)| &set[..usize::from(*count)]);
        // A time is read only under its player's bit.
        let posted = retime_ms.iter().enumerate().filter(move |(at, _)| retimes >> at & 1 == 1);
        assert!(counts.iter().all(|count| usize::from(*count) <= OVERRIDES_MAX), "bounded");
        assert!(retimes >> PLAYER_COUNT_MAX == 0, "a bit per slot");
        (crate::digest::Each(set), difficulty, crate::digest::Each(posted))
    }

    /// Whether any player has anything set or posted.
    pub fn any(&self) -> bool {
        let any = self.counts.iter().any(|c| *c > 0)
            || self.difficulty.iter().any(Option::is_some)
            || self.retimes != 0;
        assert!(self.retimes >> PLAYER_COUNT_MAX == 0, "a bit per slot");
        any
    }

    /// The difficulty `player` plays at, `base` (the game's) unless case 2 set one.
    pub fn difficulty(&self, player: u8, base: i32) -> i32 {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        self.difficulty[usize::from(player)].unwrap_or(base)
    }

    /// `player`'s computer player plays at `level` (`+0xba4`), whatever the game's difficulty:
    /// what its record in a file holds.
    pub fn set_difficulty(&mut self, player: u8, level: u32) {
        assert!((1..PLAYER_COUNT_MAX).contains(&usize::from(player)), "a player, not the world");
        let level = i32::from_ne_bytes(level.to_ne_bytes());
        self.difficulty[usize::from(player)] = Some(level);
        assert_eq!(self.difficulty(player, !level), level, "over the game's");
    }

    /// The difficulty set on `player`, none while it plays at the game's.
    pub fn level(&self, player: u8) -> Option<Difficulty> {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let raw = self.difficulty[usize::from(player)];
        assert!(player != 0 || raw.is_none(), "the world is no computer player");
        raw.map(difficulty_of)
    }

    /// Whether `player` has attributes of its own.
    pub fn lists(&self, player: u8) -> bool {
        let at = usize::from(player);
        assert!(at < PLAYER_COUNT_MAX, "a player slot");
        assert!(usize::from(self.counts[at]) <= OVERRIDES_MAX, "bounded");
        self.counts[at] > 0
    }

    /// The float of attribute `id` as an effect left it on `player`, none while the table's
    /// stands: for the fields of a computer player that its units read themselves.
    pub fn float(&self, player: u8, id: u8) -> Option<f32> {
        assert!(usize::from(id) < ATTRIBUTE_COUNT, "an attribute, not a special field");
        let at = usize::from(player);
        assert!(at < PLAYER_COUNT_MAX, "a player slot");
        let set = &self.overrides[at][..usize::from(self.counts[at])];
        let found = set.iter().find(|o| o.key == id && o.mask & THIRD != 0);
        found.map(|o| f32::from_bits(o.words[2]))
    }

    /// Sets `slots` of `key` for `player` to `words`, over what an earlier effect set.
    fn put(&mut self, player: u8, key: u8, (mask, words): (u8, [u32; 3])) {
        assert!(key < KEYS, "a known key");
        assert!(mask & !RECORD != 0 && mask <= RECORD | 7, "some slots");
        assert!(mask & RECORD == 0 || numbers_a_building(key), "a building's alone are kept apart");
        let at = usize::from(player);
        let count = usize::from(self.counts[at]);
        let found = self.overrides[at][..count].iter().position(|o| o.key == key);
        let slot = match found {
            Some(slot) => slot,
            None if count < OVERRIDES_MAX => {
                self.overrides[at][count] = Override { key, mask: 0, words: [0; 3] };
                self.counts[at] += 1;
                count
            }
            None => {
                self.dropped += 1;
                return;
            }
        };
        let entry = &mut self.overrides[at][slot];
        for (bit, (slot, value)) in entry.words.iter_mut().zip(words).enumerate() {
            if mask >> bit & 1 == 1 {
                *slot = value;
            }
        }
        // An effect sets both of a building's numbers where they are played by, over the record's.
        entry.mask = (entry.mask & !RECORD) | mask;
    }

    /// Sets attribute `key`'s slots from integers and a float.
    fn put_attribute(&mut self, player: u8, key: u8, mask: u8, (first, second, third): Slots) {
        self.put(player, key, (mask, [word(first), word(second), third.to_bits()]));
    }

    /// Case `id` of `FUN_005b0581` for one computer player, whose difficulty is `difficulty`
    /// (the game's, or the one case 2 set). `now` is the game time, for case 6's re-timing.
    /// Returns whether the case writes anything.
    pub fn set(
        &mut self,
        player: u8,
        id: u32,
        values: Values,
        (difficulty, now): (i32, u32),
    ) -> bool {
        assert!(player != 0, "the world has no computer player");
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        // A campaign's effect can carry a float that is no number where its case reads none;
        // where a case does read it, a NaN or an infinity would reach the readers' finite
        // arithmetic, so it is taken as 0 **[port: the original stores the bits]**.
        let f = if values.float.is_finite() { values.float } else { 0.0 };
        let (v1, v2) = (values.first, values.second);
        let (low, high) = ordered(values);
        // `_ftol` truncates; `fistp` rounds to nearest, ties to even.
        let truncated = X87::load(f).truncate();
        // A scenario's float may be anything, NaN included: `fistp` gives the integer
        // indefinite there, as `X87::round` does.
        let rounded = X87::load(f).round();
        #[allow(clippy::cast_precision_loss, reason = "the original's integer, as a float")]
        let (truncated_f, rounded_f) = (truncated as f32, rounded as f32);
        let Ok(id) = u8::try_from(id) else { return false };
        match id {
            1 | 6 | 13 | 16 | 19 | 28 | 87 | 89 => {
                self.put_attribute(player, id, FIRST | SECOND, (low, high, 0.0));
                if id == 6 {
                    self.retimes |= 1 << player;
                    self.retime_ms[usize::from(player)] = now;
                }
            }
            2 => self.difficulty[usize::from(player)] = Some(v1),
            21 => self.put(player, LATER_BOUNDS, (FIRST | SECOND, [word(low), word(high), 0])),
            4 => self.put_attribute(player, id, FIRST | SECOND | THIRD, (v1, v1, f)),
            5 | 44 => self.put_attribute(player, id, FIRST | SECOND | THIRD, (v1, v2, truncated_f)),
            7 | 23 | 102 => self.put_attribute(player, id, FIRST | SECOND, (v1, v2, 0.0)),
            29 | 96 => self.put_attribute(player, 29, FIRST | SECOND, (v1, v2, 0.0)),
            11 => self.put_attribute(player, id, FIRST | SECOND | THIRD, (v1, v1, truncated_f)),
            12 => self.put_attribute(player, id, FIRST, (v2, 0, 0.0)),
            14 => self.put(player, DROP_DISTANCE, (FIRST, [word(v1), 0, 0])),
            8..=10
            | 15
            | 18
            | 25..=27
            | 46
            | 47
            | 55..=66
            | 86
            | 99
            | 100
            | 103
            | 104
            | 105
            | 106
            | 113
            | 118
            | 120 => self.put_attribute(player, id, FIRST, (v1, 0, 0.0)),
            20 | 22 | 43 | 45 | 48 | 53 | 69..=85 | 90 | 91 | 111 | 112 => {
                self.put_attribute(player, id, THIRD, (0, 0, f));
            }
            54 | 110 => self.put_attribute(player, 110, THIRD, (0, 0, f)),
            49..=52 => self.put_attribute(player, id, FIRST | SECOND | THIRD, (v1, v2, f)),
            30..=42 | 108 | 109 => {
                self.put_attribute(player, id, FIRST | THIRD, (v1, 0, rounded_f));
            }
            95 => self.put_attribute(player, id, FIRST | SECOND, (v1, rounded, 0.0)),
            97 | 98 => self.put_attribute(player, id, FIRST | SECOND | THIRD, (v1, v2, rounded_f)),
            67 => {
                let scaled = (X87::load(f) * 0.01f32).store();
                self.put_attribute(player, id, THIRD, (0, 0, scaled));
            }
            68 => self.put(player, PLAN_SECONDS, (THIRD, [0, 0, f.to_bits()])),
            119 => self.put(player, SIEGE_SHARE, (THIRD, [0, 0, f.to_bits()])),
            88 | 114..=116 => {
                let key = match id {
                    88 => REPLENISH_MS,
                    114 => TOWN_GUARD_MS,
                    115 => AID_DEATHMATCH_MS,
                    _ => REPLENISH_DEATHMATCH_MS,
                };
                self.put(
                    player,
                    key,
                    (FIRST | SECOND | THIRD, [word(v1), word(v2), word(truncated)]),
                );
            }
            121 => {
                // The hard slot is the third, a float the port truncates again.
                let Some(slot) = slot_of(difficulty) else { return true };
                #[allow(clippy::cast_precision_loss, reason = "a few minutes")]
                let words = [word(v1), word(v1), (v1 as f32).to_bits()];
                self.put(player, id, (1 << slot, words));
            }
            122 | 123 => {
                let Some(slot) = slot_of(difficulty) else { return true };
                let key = if id == 122 { DEATHMATCH_FREQUENCY } else { DEATHMATCH_INITIAL };
                self.put(player, key, (1 << slot, [f.to_bits(); 3]));
            }
            _ => return false,
        }
        assert!(self.counts[usize::from(player)] as usize <= OVERRIDES_MAX, "bounded");
        true
    }

    /// Sets one slot of attribute `id` for `player` to `bits`, as its file's record has it
    /// (`super::file_tuning`); slot 0, 1 or 2 is the first, the second or the third value.
    ///
    /// The building types' desired numbers and caps are only kept for the record. The original
    /// copies them from the table into the civilization manager's maps as it makes the player
    /// (`EECPCivilizationManager` 0046bffc, called by `Initialize` 00431697), `CheckBuildingCounts`
    /// (0046cd18) reads those maps, and `EEComputerPlayer::Load` (004321de) then writes the
    /// player's fields and not the maps. Set AI Variable's setters write both (005b4c79).
    pub(super) fn put_slot(&mut self, player: u8, id: u8, (slot, bits): (u8, u32)) {
        assert!(usize::from(id) < ATTRIBUTE_COUNT, "an attribute");
        assert!(slot < 3 && player != 0, "a slot, and a player");
        let mut words = [0; 3];
        words[usize::from(slot)] = bits;
        let record = if numbers_a_building(id) { RECORD } else { 0 };
        self.put(player, id, (1 << slot | record, words));
    }

    /// Sets one of the fields no attribute expresses, as a file's record has it: `field` is its
    /// offset in `EEComputerPlayer`, `words` its words (one, two or three). Whether it is one.
    pub(super) fn put_field(&mut self, player: u8, field: u16, words: [u32; 3]) -> bool {
        assert!(player != 0, "the world has no computer player");
        let all = FIRST | SECOND | THIRD;
        let (key, mask, words) = match field {
            0xcf8 => (LATER_BOUNDS, FIRST | SECOND, words),
            0xe10 => (DROP_DISTANCE, FIRST, words),
            0xeb0 => (REPLENISH_MS, all, words),
            0xebc => (REPLENISH_DEATHMATCH_MS, all, words),
            0xe98 => (TOWN_GUARD_MS, all, words),
            0xea4 => (AID_DEATHMATCH_MS, all, words),
            0xc5c => (PLAN_SECONDS, THIRD, [0, 0, words[0]]),
            0xc3c => (SIEGE_SHARE, THIRD, [0, 0, words[0]]),
            _ => return false,
        };
        self.put(player, key, (mask, words));
        assert!(self.counts[usize::from(player)] > 0 || self.dropped > 0, "kept or counted");
        true
    }

    /// `base` with `player`'s overrides on it, the difficulty it plays at, and the fields the
    /// attributes cannot express.
    pub fn apply(
        &self,
        player: u8,
        (attributes, base): (&mut [Attribute; ATTRIBUTE_COUNT], &[Attribute; ATTRIBUTE_COUNT]),
        difficulty: &mut Difficulty,
        direct: &mut Direct,
    ) {
        *attributes = *base;
        *direct = Direct::default();
        let at = usize::from(player);
        if let Some(raw) = self.difficulty[at] {
            *difficulty = difficulty_of(raw);
        }
        let set = &self.overrides[at][..usize::from(self.counts[at])];
        for entry in set.iter().filter(|entry| entry.mask & RECORD == 0) {
            apply_one(entry, attributes, direct);
        }
        assert!(at < PLAYER_COUNT_MAX, "a player slot");
        assert!(usize::from(self.counts[at]) <= OVERRIDES_MAX, "bounded");
    }

    /// Lays on `attributes`, as [`Variables::apply`] left them, the numbers `player`'s file holds
    /// and nothing plays by: what its record is written from.
    pub(super) fn apply_record(&self, player: u8, attributes: &mut [Attribute; ATTRIBUTE_COUNT]) {
        let at = usize::from(player);
        assert!(at < PLAYER_COUNT_MAX, "a player slot");
        let set = &self.overrides[at][..usize::from(self.counts[at])];
        for entry in set.iter().filter(|entry| entry.mask & RECORD != 0) {
            assert!(numbers_a_building(entry.key), "a building's numbers");
            apply_one(entry, attributes, &mut Direct::default());
        }
    }

    /// Takes the attack re-timings posted: a bit per player and the time each was asked at.
    pub fn take_retimes(&mut self) -> (u32, [u32; PLAYER_COUNT_MAX]) {
        let taken = (self.retimes, self.retime_ms);
        self.retimes = 0;
        self.retime_ms = [0; PLAYER_COUNT_MAX];
        assert_eq!(self.retimes, 0, "emptied");
        assert!(taken.0 & 1 == 0, "the world is never re-timed");
        taken
    }

    /// Its words, in the order the save and the checksum take them: per player a header (the
    /// count, and bit 8 for a difficulty), the difficulty, and each override's key and mask
    /// and three words; then the re-timings.
    pub fn visit(&self, visit: &mut dyn FnMut(u32)) {
        for at in 0..PLAYER_COUNT_MAX {
            let count = usize::from(self.counts[at]);
            let difficulty = self.difficulty[at];
            visit(u32::from(self.counts[at]) | u32::from(difficulty.is_some()) << 8);
            visit(word(difficulty.unwrap_or(0)));
            for entry in &self.overrides[at][..count] {
                visit(u32::from(entry.key) | u32::from(entry.mask) << 8);
                entry.words.iter().for_each(|w| visit(*w));
            }
        }
        visit(self.retimes);
        self.retime_ms.iter().for_each(|w| visit(*w));
        assert!(self.retimes >> PLAYER_COUNT_MAX == 0, "a bit per slot");
    }

    /// The variables from the words [`Variables::visit`] gives, taken one at a time from
    /// `next`; `None` for a count, key or mask no effect makes, or words that run out.
    pub fn read(next: &mut dyn FnMut() -> Option<u32>) -> Option<Variables> {
        let mut variables = Variables::EMPTY;
        for at in 0..PLAYER_COUNT_MAX {
            let header = next()?;
            let (count, has_difficulty) = (header & 0xff, header >> 8);
            if crate::map::index(count) > OVERRIDES_MAX
                || has_difficulty > 1
                || (at == 0 && header != 0)
            {
                return None;
            }
            let difficulty = signed(next()?);
            if has_difficulty == 0 && difficulty != 0 {
                return None;
            }
            variables.difficulty[at] = (has_difficulty == 1).then_some(difficulty);
            for slot in 0..crate::map::index(count) {
                let tag = next()?;
                let (key, mask) = (tag & 0xff, tag >> 8);
                if key >= u32::from(KEYS) || mask & 7 == 0 || mask > 15 {
                    return None;
                }
                let words = [next()?, next()?, next()?];
                let key = u8::try_from(key).expect("checked");
                let mask = u8::try_from(mask).expect("checked");
                if mask & RECORD != 0 && !numbers_a_building(key) {
                    return None;
                }
                variables.overrides[at][slot] = Override { key, mask, words };
            }
            variables.counts[at] = u8::try_from(count).expect("checked");
        }
        variables.retimes = next()?;
        if variables.retimes >> PLAYER_COUNT_MAX != 0 || variables.retimes & 1 == 1 {
            return None;
        }
        for slot in &mut variables.retime_ms {
            *slot = next()?;
        }
        assert!(variables.counts[0] == 0, "the world has none");
        assert!(variables.retimes & 1 == 0, "nor a re-timing");
        Some(variables)
    }
}

/// An attribute's three slots: two integers and a float.
type Slots = (i32, i32, f32);

/// Whether attribute `id` holds a building type's desired number and cap, and a file's record
/// holds them (the Tower's 95 and the anti-aircraft gun's 109 are in no file).
fn numbers_a_building(id: u8) -> bool {
    assert!(id < KEYS, "a known key");
    matches!(id, 30..=42 | 108)
}

/// One override on the attributes or the direct fields.
fn apply_one(entry: &Override, attributes: &mut [Attribute; ATTRIBUTE_COUNT], direct: &mut Direct) {
    let [first, second, third] = entry.words;
    let has = |bit: u8| entry.mask & bit != 0;
    match entry.key {
        key if usize::from(key) < ATTRIBUTE_COUNT => {
            let attribute = &mut attributes[usize::from(key)];
            if has(FIRST) {
                attribute.first = signed(first);
            }
            if has(SECOND) {
                attribute.second = signed(second);
            }
            if has(THIRD) {
                attribute.third = f32::from_bits(third);
                direct.assist_scaled |= key == 4;
            }
        }
        LATER_BOUNDS => direct.later_bounds = Some((signed(first), signed(second))),
        DROP_DISTANCE => direct.drop_distance = Some(signed(first)),
        REPLENISH_MS => direct.replenish_ms = Some([signed(first), signed(second), signed(third)]),
        TOWN_GUARD_MS => {
            direct.town_guard_ms = Some([signed(first), signed(second), signed(third)])
        }
        AID_DEATHMATCH_MS => {
            direct.town_guard_deathmatch_ms = Some([signed(first), signed(second), signed(third)]);
        }
        REPLENISH_DEATHMATCH_MS => {
            direct.replenish_deathmatch_ms = Some([signed(first), signed(second), signed(third)]);
        }
        PLAN_SECONDS => direct.plan_seconds = Some(f32::from_bits(third)),
        SIEGE_SHARE => direct.siege_share = Some(f32::from_bits(third)),
        DEATHMATCH_FREQUENCY | DEATHMATCH_INITIAL => {
            let scales = if entry.key == DEATHMATCH_FREQUENCY {
                &mut direct.deathmatch_frequency
            } else {
                &mut direct.deathmatch_initial
            };
            for (slot, scale) in scales.iter_mut().enumerate() {
                if entry.mask >> slot & 1 == 1 {
                    *scale = Some(f32::from_bits(entry.words[slot]));
                }
            }
        }
        _ => unreachable!("the reader refuses other keys"),
    }
    assert!(entry.mask != 0, "an override sets something");
}

/// The slot of a per-difficulty field the port reads, for a difficulty: any other number's is
/// hard's, as the readers of the defence's and the aid's times have it (004775f3, 004808d5).
pub fn slot(difficulty: Difficulty) -> usize {
    let slot = match difficulty {
        Difficulty::Easy => 0,
        Difficulty::Medium => 1,
        Difficulty::Hard | Difficulty::Other => 2,
    };
    assert!(slot < 3, "three slots");
    slot
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(first: i32, second: i32, float: f32) -> Values {
        Values { first, second, float }
    }

    fn applied(
        variables: &Variables,
        player: u8,
    ) -> ([Attribute; ATTRIBUTE_COUNT], Difficulty, Direct) {
        let base = [Attribute { first: 7, second: 8, third: 9.5 }; ATTRIBUTE_COUNT];
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let (mut difficulty, mut direct) = (Difficulty::Medium, Direct::default());
        variables.apply(player, (&mut attributes, &base), &mut difficulty, &mut direct);
        (attributes, difficulty, direct)
    }

    /// The switch's ranges, as 005b0581 stores them: the smaller integer low and the larger
    /// high whatever their order (cases 1 and 13); case 6 also posts a re-timing at the
    /// effect's time; case 21 sets the later bounds, not attribute 21.
    #[test]
    fn ranges_are_stored_ordered() {
        let mut variables = Variables::EMPTY;
        assert!(variables.set(2, 1, values(40, 20, 0.0), (1, 500)));
        assert!(variables.set(2, 13, values(90, 70, 0.0), (1, 500)));
        assert!(variables.set(2, 6, values(3, 9, 0.0), (1, 700)));
        assert!(variables.set(2, 21, values(9, 1, 0.0), (1, 700)));
        let (attributes, _, direct) = applied(&variables, 2);
        assert_eq!((attributes[1].first, attributes[1].second), (20, 40));
        assert_eq!((attributes[13].first, attributes[13].second), (70, 90));
        assert_eq!(attributes[1].third, 9.5, "the third untouched");
        assert_eq!(attributes[21], Attribute { first: 7, second: 8, third: 9.5 }, "not 21");
        assert_eq!(direct.later_bounds, Some((1, 9)));
        let (retimes, at) = variables.take_retimes();
        assert_eq!((retimes, at[2]), (1 << 2, 700), "posted at the effect's time");
        assert_eq!(variables.take_retimes().0, 0, "once");
        let (other, _, _) = applied(&variables, 3);
        assert_eq!(other[1], Attribute { first: 7, second: 8, third: 9.5 }, "another player's own");
    }

    /// The original's oddities: case 2 sets the difficulty; case 12's second integer wins its
    /// one field; 96 writes 29's modifier and 54 writes 110's share; a building case takes the
    /// float rounded to even as its cap; case 3 has no case and writes nothing.
    #[test]
    fn the_switch_keeps_its_oddities() {
        let mut variables = Variables::EMPTY;
        assert!(variables.set(4, 2, values(0, 5, 0.0), (1, 0)));
        assert!(variables.set(4, 12, values(60, 40, 0.0), (1, 0)));
        assert!(variables.set(4, 96, values(150, 75, 0.0), (1, 0)));
        assert!(variables.set(4, 54, values(0, 0, 0.25), (1, 0)));
        assert!(variables.set(4, 30, values(3, 0, 2.5), (1, 0)));
        assert!(!variables.set(4, 3, values(1, 1, 1.0), (1, 0)), "no case 3");
        let (attributes, difficulty, _) = applied(&variables, 4);
        assert_eq!(difficulty, Difficulty::Easy, "case 2 is the difficulty");
        assert_eq!(attributes[2], Attribute { first: 7, second: 8, third: 9.5 }, "not 2");
        assert_eq!(attributes[12].first, 40, "the second wins");
        assert_eq!(attributes[12].second, 8, "the other weight untouched");
        assert_eq!((attributes[29].first, attributes[29].second), (150, 75), "96 is 29");
        assert_eq!(attributes[96].first, 7, "96 itself untouched");
        assert_eq!((attributes[110].third, attributes[54].third), (0.25, 9.5), "54 is 110");
        assert_eq!((attributes[30].first, attributes[30].third), (3, 2.0), "2.5 to even");
        assert_eq!(attributes[3], Attribute { first: 7, second: 8, third: 9.5 });
    }

    /// The fields the attributes cannot express: case 88's minutes go in as the milliseconds
    /// field, case 14's distance unrooted, and a per-difficulty setter writes only the
    /// difficulty's slot, and nothing for a difficulty past hard.
    #[test]
    fn direct_fields_and_difficulty_slots() {
        let mut variables = Variables::EMPTY;
        assert!(variables.set(5, 88, values(10, 6, 4.7), (1, 0)));
        assert!(variables.set(5, 115, values(11, 7, 5.9), (1, 0)));
        assert!(variables.set(5, 116, values(12, 8, 6.2), (1, 0)));
        assert!(variables.set(5, 14, values(9, 0, 0.0), (1, 0)));
        assert!(variables.set(5, 122, values(0, 0, 0.5), (2, 0)));
        assert!(variables.set(5, 123, values(0, 0, 0.5), (7, 0)));
        assert!(variables.set(5, 121, values(5, 0, 0.0), (1, 0)));
        let (attributes, _, direct) = applied(&variables, 5);
        assert_eq!(direct.replenish_ms, Some([10, 6, 4]), "raw, truncated");
        assert_eq!(direct.town_guard_deathmatch_ms, Some([11, 7, 5]), "raw too");
        assert_eq!(direct.replenish_deathmatch_ms, Some([12, 8, 6]), "raw too");
        assert_eq!(attributes[115], attributes[116], "the tables' minutes untouched");
        assert_eq!(direct.drop_distance, Some(9));
        assert_eq!(direct.deathmatch_frequency, [None, None, Some(0.5)]);
        assert_eq!(direct.deathmatch_initial, [None; 3], "no slot for 7");
        assert_eq!((attributes[121].first, attributes[121].second), (7, 5), "medium's slot");
    }

    /// The words round-trip, and words no effect makes are refused.
    #[test]
    fn variables_round_trip() {
        let mut variables = Variables::EMPTY;
        assert!(!variables.any());
        assert!(variables.set(3, 6, values(1, 2, 0.0), (1, 40)));
        assert!(variables.set(3, 20, values(0, 0, 0.75), (1, 40)));
        assert!(variables.set(9, 2, values(-3, 0, 0.0), (1, 40)));
        assert!(variables.any());
        let mut words = [0u32; 512];
        let mut count = 0usize;
        variables.visit(&mut |w| {
            words[count] = w;
            count += 1;
        });
        let mut at = 0usize;
        let mut next = || {
            at += 1;
            words[..count].get(at - 1).copied()
        };
        assert_eq!(Variables::read(&mut next), Some(variables), "the same back");
        words[0] = 1;
        let mut at = 0usize;
        let mut next = || {
            at += 1;
            words[..count].get(at - 1).copied()
        };
        assert_eq!(Variables::read(&mut next), None, "the world holds none");
        let mut empty = || None;
        assert_eq!(Variables::read(&mut empty), None, "words run out");
    }
}
