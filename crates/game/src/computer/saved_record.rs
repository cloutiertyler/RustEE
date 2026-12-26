//! A computer player's record written from the world alone, as `EEComputerPlayer::Save`
//! (0043ded9) writes it after `EEPlayer::Save` (`notes/saved-games-format.md` 11): the
//! inverse of what a load takes (`computer::loaded`), and the tuning block and closing words
//! from the attributes as `Initialize` (00431697) copies them into the player's fields.
//!
//! `Initialize` was read in the disassembly (00431697..004321de) **[sure]**: each field is an
//! attribute's slot of `dbcpbehavior` as the table holds it ([`Source::Raw`]), its integers in
//! minutes times 60000 ([`Source::Minutes`]), `_ftol` of its float (`FUN_0053ba92` after an
//! `fld`, [`Source::Truncated`]) or that in minutes, or a hundredth of a slot (`fild` or
//! `fld`, then `fmul` by the `f32` 0.01 at 008265b4, stored as `f32`, [`Source::Hundredth`]).
//! The drop-off distance `+0xe10` is attribute 14's first integer rooted in double precision
//! and rounded to nearest. Set AI Variable writes the same fields (`computer::variables`): the
//! port keeps its writes as attribute overrides, which these sources read back, and as the
//! fields themselves where the attributes cannot express them ([`super::variables::Direct`]).

use super::{ATTRIBUTE_COUNT, Attribute, Computer, Computers};
use crate::scalar::X87;
use crate::world::{PLAYER_COUNT_MAX, World};
use scenario::computer_fields::{Computer as Saved, Tuning};
use scenario::persist::Field;

/// An attribute's slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    First,
    Second,
    Third,
}

use Slot::{First, Second, Third};

/// How `Initialize` fills a field from an attribute (by id).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    /// The slot's bits as the table holds them.
    Raw(Slot, u8),
    /// An integer slot times 60000 (minutes to milliseconds), wrapping as `imul` does.
    Minutes(Slot, u8),
    /// The float truncated toward zero (`_ftol`).
    Truncated(u8),
    /// The float truncated, times 60000.
    TruncatedMinutes(u8),
    /// A hundredth of the slot, an `f32`.
    Hundredth(Slot, u8),
    /// The float squared: the table's loader squares attribute 48's in place
    /// (`FUN_004d070e`), before `Initialize` copies it (`World::set_retaliation_range`).
    Squared(u8),
}

use Source::{Hundredth, Minutes, Raw, Squared, Truncated, TruncatedMinutes};

/// The fields `Initialize` copies from the attributes, by offset in `EEComputerPlayer`, in its
/// order (00431697, read in the disassembly). `+0xe10` is left out: it is rooted
/// ([`drop_distance_field`]).
const SOURCES: [(u16, Source); 189] = [
    (0xcc0, Minutes(First, 4)),
    (0xcc4, Minutes(Second, 4)),
    (0xcc8, TruncatedMinutes(4)),
    (0xc68, Raw(Third, 111)),
    (0xc6c, Raw(Third, 112)),
    (0xe94, Raw(First, 113)),
    (0xbb4, Raw(Third, 67)),
    (0xcd0, Raw(First, 52)),
    (0xbc0, Raw(Third, 52)),
    (0xbbc, Hundredth(Second, 52)),
    (0xcd4, Raw(First, 10)),
    (0xbb8, Raw(Third, 91)),
    (0xcd8, Raw(First, 25)),
    (0xcdc, Raw(First, 26)),
    (0xce0, Raw(First, 27)),
    (0xce4, Raw(Second, 13)),
    (0xce8, Raw(First, 13)),
    (0xbc4, Raw(Third, 22)),
    (0xcec, Raw(First, 7)),
    (0xcf0, Raw(Second, 7)),
    (0xcf4, Raw(Second, 19)),
    (0xcf8, Raw(First, 19)),
    (0xcfc, Raw(Second, 6)),
    (0xd00, Raw(First, 6)),
    (0xd04, Raw(First, 18)),
    (0xd08, Raw(First, 2)),
    (0xd0c, Raw(Second, 2)),
    (0xd20, Raw(Second, 19)),
    (0xd24, Raw(First, 19)),
    (0xd28, Raw(Second, 1)),
    (0xd2c, Raw(First, 1)),
    (0xbc8, Raw(Third, 45)),
    (0xd30, Raw(First, 11)),
    (0xd34, Raw(Second, 11)),
    (0xd38, Truncated(11)),
    (0xbcc, Raw(Third, 53)),
    (0xbd0, Raw(Third, 110)),
    (0xbd4, Raw(Third, 54)),
    (0xd3c, Raw(First, 120)),
    (0xeec, Minutes(Second, 105)),
    (0xbe0, Hundredth(First, 105)),
    (0xbd8, Raw(Third, 90)),
    (0xd40, Raw(First, 17)),
    (0xd44, Raw(First, 16)),
    (0xbdc, Raw(Third, 3)),
    (0xd48, Raw(First, 96)),
    (0xd4c, Raw(Second, 96)),
    (0xd50, Raw(Second, 87)),
    (0xd54, Raw(First, 87)),
    (0xd58, Raw(Second, 28)),
    (0xd5c, Raw(First, 28)),
    (0xd6c, Raw(Second, 102)),
    (0xd68, Raw(First, 102)),
    (0xbe4, Hundredth(First, 107)),
    (0xbe8, Hundredth(Second, 107)),
    (0xbec, Hundredth(Third, 107)),
    (0xd60, Raw(First, 29)),
    (0xd64, Raw(Second, 29)),
    (0xd70, Raw(First, 97)),
    (0xd74, Raw(Second, 97)),
    (0xd78, Truncated(97)),
    (0xbf0, Raw(Third, 71)),
    (0xbf4, Raw(Third, 77)),
    (0xbf8, Raw(Third, 70)),
    (0xbfc, Raw(Third, 72)),
    (0xc00, Raw(Third, 79)),
    (0xc04, Raw(Third, 83)),
    (0xc08, Raw(Third, 80)),
    (0xc0c, Raw(Third, 74)),
    (0xc10, Raw(Third, 84)),
    (0xc14, Raw(Third, 81)),
    (0xc18, Raw(Third, 75)),
    (0xc1c, Raw(Third, 85)),
    (0xc20, Raw(Third, 76)),
    (0xc24, Raw(Third, 78)),
    (0xc28, Raw(Third, 73)),
    (0xc2c, Raw(Third, 82)),
    (0xd7c, Raw(First, 51)),
    (0xc34, Raw(Third, 51)),
    (0xc30, Hundredth(Second, 51)),
    (0xd84, Raw(First, 46)),
    (0xd80, Raw(First, 47)),
    (0xd88, Raw(Second, 89)),
    (0xd8c, Raw(First, 89)),
    (0xd90, Raw(First, 8)),
    (0xd94, Raw(First, 86)),
    (0xd98, Truncated(109)),
    (0xd9c, Truncated(36)),
    (0xda0, Truncated(31)),
    (0xda4, Truncated(30)),
    (0xda8, Truncated(33)),
    (0xdac, Truncated(41)),
    (0xdb0, Truncated(40)),
    (0xdb4, Truncated(37)),
    (0xdb8, Truncated(42)),
    (0xdbc, Truncated(35)),
    (0xdd4, Truncated(38)),
    (0xdc0, Truncated(34)),
    (0xdc4, Truncated(32)),
    (0xdc8, Truncated(108)),
    (0xdcc, Truncated(39)),
    (0xdd0, Raw(Second, 95)),
    (0xc38, Raw(Third, 20)),
    (0xc3c, Hundredth(Third, 119)),
    (0xc40, Squared(48)),
    (0xdd8, Raw(First, 103)),
    (0xddc, Raw(Second, 103)),
    (0xde0, Raw(First, 106)),
    (0xde4, Raw(Second, 106)),
    (0xde8, Raw(First, 104)),
    (0xdec, Raw(Second, 104)),
    (0xc44, Raw(Third, 43)),
    (0xc48, Raw(Third, 69)),
    (0xdf0, Raw(First, 98)),
    (0xdf4, Raw(Second, 98)),
    (0xdf8, Truncated(98)),
    (0xdfc, Raw(First, 49)),
    (0xc4c, Raw(Third, 49)),
    (0xc50, Hundredth(Second, 49)),
    (0xe00, Raw(First, 50)),
    (0xc54, Raw(Third, 50)),
    (0xc58, Hundredth(Second, 50)),
    (0xe04, Raw(First, 15)),
    (0xe08, Raw(First, 23)),
    (0xe0c, Raw(Second, 23)),
    (0xe14, Raw(First, 101)),
    (0xe18, Raw(First, 9)),
    (0xe1c, Raw(First, 99)),
    (0xe20, Raw(First, 66)),
    (0xe24, Raw(First, 65)),
    (0xe28, Raw(First, 64)),
    (0xe2c, Raw(First, 58)),
    (0xe30, Raw(First, 56)),
    (0xe34, Raw(First, 55)),
    (0xe38, Raw(First, 62)),
    (0xe3c, Raw(First, 61)),
    (0xe40, Raw(First, 59)),
    (0xe44, Raw(First, 60)),
    (0xe48, Raw(First, 57)),
    (0xe4c, Raw(First, 63)),
    (0xc5c, Raw(Third, 68)),
    (0xc64, Hundredth(First, 12)),
    (0xc60, Hundredth(Second, 12)),
    (0xe50, Raw(First, 109)),
    (0xe54, Raw(First, 36)),
    (0xe58, Raw(First, 31)),
    (0xe5c, Raw(First, 30)),
    (0xe60, Raw(First, 33)),
    (0xe64, Raw(First, 41)),
    (0xe68, Raw(First, 40)),
    (0xe6c, Raw(First, 37)),
    (0xe70, Raw(First, 42)),
    (0xe74, Raw(First, 35)),
    (0xe8c, Raw(First, 38)),
    (0xe78, Raw(First, 34)),
    (0xe7c, Raw(First, 32)),
    (0xe80, Raw(First, 108)),
    (0xe84, Raw(First, 39)),
    (0xe88, Raw(First, 95)),
    (0xe90, Raw(First, 100)),
    (0xc70, Raw(Third, 95)),
    (0xca4, Raw(First, 44)),
    (0xca8, Raw(Second, 44)),
    (0xcac, Truncated(44)),
    (0xcb0, Raw(First, 5)),
    (0xcb4, Raw(Second, 5)),
    (0xcb8, Truncated(5)),
    (0xcbc, Raw(First, 118)),
    (0xeb0, Minutes(First, 88)),
    (0xeb4, Minutes(Second, 88)),
    (0xeb8, TruncatedMinutes(88)),
    (0xebc, Minutes(First, 116)),
    (0xec0, Minutes(Second, 116)),
    (0xec4, TruncatedMinutes(116)),
    (0xe98, Minutes(First, 114)),
    (0xe9c, Minutes(Second, 114)),
    (0xea0, TruncatedMinutes(114)),
    (0xea4, Minutes(First, 115)),
    (0xea8, Minutes(Second, 115)),
    (0xeac, TruncatedMinutes(115)),
    (0xec8, Raw(First, 121)),
    (0xecc, Raw(Second, 121)),
    (0xed0, Truncated(121)),
    (0xc74, Hundredth(First, 122)),
    (0xc78, Hundredth(Second, 122)),
    (0xc7c, Hundredth(Third, 122)),
    (0xc80, Hundredth(First, 123)),
    (0xc84, Hundredth(Second, 123)),
    (0xc88, Hundredth(Third, 123)),
];

/// The tuning block's 109 words (`EEComputerPlayer::Save` 0043ded9, Save indices 11 to 119),
/// by field offset.
const WORDS: [u16; 109] = [
    0xbb4, 0xcd0, 0xbc0, 0xbbc, 0xcd4, 0xbb8, 0xcd8, 0xcdc, 0xce0, 0xce4, 0xce8, 0xbc4, 0xcf4,
    0xcf8, 0xcfc, 0xd00, 0xd04, 0xd20, 0xd24, 0xd28, 0xd2c, 0xbc8, 0xbd8, 0xd40, 0xd44, 0xbdc,
    0xd50, 0xd54, 0xd58, 0xd5c, 0xbf0, 0xbf4, 0xbf8, 0xbfc, 0xc00, 0xc04, 0xc08, 0xc0c, 0xc10,
    0xc14, 0xc18, 0xc1c, 0xc20, 0xc24, 0xc28, 0xc2c, 0xd7c, 0xc34, 0xc30, 0xd84, 0xd80, 0xd88,
    0xd8c, 0xd90, 0xd94, 0xd9c, 0xda0, 0xda4, 0xda8, 0xdac, 0xdb0, 0xdb4, 0xdb8, 0xdbc, 0xdd4,
    0xdc0, 0xdc4, 0xdcc, 0xc38, 0xc40, 0xc44, 0xc48, 0xdfc, 0xc4c, 0xc50, 0xe00, 0xc54, 0xc58,
    0xe04, 0xe10, 0xe18, 0xe20, 0xe24, 0xe28, 0xe2c, 0xe30, 0xe34, 0xe38, 0xe3c, 0xe40, 0xe44,
    0xe48, 0xe4c, 0xc5c, 0xc64, 0xc60, 0xe54, 0xe58, 0xe5c, 0xe60, 0xe64, 0xe68, 0xe6c, 0xe70,
    0xe74, 0xe8c, 0xe78, 0xe7c, 0xe84,
];

/// The tuning block's 31 closing words (indices 129 to 159): the difficulty `+0xba4` first and
/// the expansion time `+0xee8` (less the clock) as the 16th.
const TAIL: [u16; 31] = [
    0xba4, 0xcec, 0xcf0, 0xd08, 0xd0c, 0xd30, 0xd38, 0xd48, 0xd4c, 0xd60, 0xd64, 0xdf0, 0xdf8,
    0xe08, 0xe0c, 0xee8, 0xe80, 0xdc8, 0xdd8, 0xddc, 0xde0, 0xde4, 0xde8, 0xdec, 0xbcc, 0xbd0,
    0xbd4, 0xeec, 0xbe0, 0xc68, 0xc6c,
];

/// The 32 closing words (indices 165 to 196): the favourites `+0xbac` and `+0xbb0` and the
/// island time `+0xef0` among the copies.
const CLOSING: [u16; 32] = [
    0xeb0, 0xeb4, 0xeb8, 0xebc, 0xec0, 0xec4, 0xe98, 0xe9c, 0xea0, 0xea4, 0xea8, 0xeac, 0xdf4,
    0xd34, 0xcc0, 0xcc4, 0xcc8, 0xca4, 0xca8, 0xcac, 0xcb0, 0xcb4, 0xcb8, 0xcbc, 0xc3c, 0xd3c,
    0xbac, 0xbb0, 0xef0, 0xd70, 0xd74, 0xd78,
];

/// The words of the tuning block and of the closing part.
pub(super) const SAVED_WORDS: usize = 1 + WORDS.len() + TAIL.len() + CLOSING.len();

/// Milliseconds in a minute, as `Initialize` multiplies (`imul eax, eax, 0xea60`).
const MINUTE_MS: i32 = 60_000;
/// The toggle bytes that no toggle the port keeps stands for (`+0xefe`, `+0xf01`): set by
/// `Initialize` and written as it left them.
const UNKEPT_TOGGLE: u8 = 1;
/// The favourites `Initialize` sets before any is drawn: land, sea and air.
const FAVORITES_AT_FIRST: [u32; 3] = [0x14, 0xf2, 0x48];

/// The fields a load of `saved` leaves in the player, by offset, in the record's order.
pub(super) fn saved_words(saved: &Saved<'_>) -> [(u16, u32); SAVED_WORDS] {
    let mut words = [(0xe94, saved.closing_word); SAVED_WORDS];
    let named = WORDS.iter().zip(saved.tuning.words);
    let named = named.chain(TAIL.iter().zip(saved.tuning.tail));
    let named = named.chain(CLOSING.iter().zip(saved.closing));
    for (slot, (offset, word)) in words[1..].iter_mut().zip(named) {
        *slot = (*offset, word);
    }
    assert_eq!(words[0].0, 0xe94, "the closing word first");
    assert_eq!(words[SAVED_WORDS - 1].0, CLOSING[31], "and the last of the 32 last");
    words
}

/// The slot of an attribute that the field at `offset` is read back from, and its bits there:
/// [`sourced`] turned round. `None` for a field no attribute fills, or a word that none of its
/// values would leave.
pub(super) fn slot_from(offset: u16, word: u32) -> Option<(u8, (u8, u32))> {
    let (_, source) = SOURCES.iter().find(|(at, _)| *at == offset)?;
    let signed = i32::from_ne_bytes(word.to_ne_bytes());
    let number = |slot: Slot| match slot {
        First => 0u8,
        Second => 1,
        Third => 2,
    };
    #[allow(clippy::cast_precision_loss, reason = "read back and compared below")]
    let float = |value: i32| (value as f32).to_bits();
    let (id, slot, value) = match *source {
        Raw(slot, id) => (id, slot, word),
        Minutes(slot, id) => (id, slot, bits(signed / MINUTE_MS)),
        Truncated(id) => (id, Third, float(signed)),
        TruncatedMinutes(id) => (id, Third, float(signed / MINUTE_MS)),
        // The raw word, which `float` gives the reader unsquared (`Fields::retaliation`).
        Squared(id) => return f32::from_bits(word).is_finite().then_some((id, (2, word))),
        Hundredth(slot, id) => {
            let whole = X87::load(f32::from_bits(word)) * 100.0f32;
            let value = whole.store();
            if !value.is_finite() {
                return None;
            }
            (id, slot, if slot == Third { value.to_bits() } else { bits(X87::load(value).round()) })
        }
    };
    if slot == Third && !f32::from_bits(value).is_finite() {
        return None;
    }
    let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
    let attribute = &mut attributes[usize::from(id)];
    match slot {
        First => attribute.first = i32::from_ne_bytes(value.to_ne_bytes()),
        Second => attribute.second = i32::from_ne_bytes(value.to_ne_bytes()),
        Third => attribute.third = f32::from_bits(value),
    }
    assert!(number(slot) < 3, "one of the three");
    (sourced(&attributes, *source) == word).then_some((id, (number(slot), value)))
}

/// The word `Initialize` leaves in the field at `offset` from the table alone.
pub(super) fn from_table(base: &[Attribute; ATTRIBUTE_COUNT], offset: u16) -> u32 {
    let fields = Fields {
        attributes: base,
        base,
        direct: &super::variables::Direct::default(),
        difficulty: 0,
        favorites: FAVORITES_AT_FIRST,
        island_ms: 0,
        expansion: 0,
        retaliation: None,
    };
    assert!(!super::file_tuning::WORLD_FIELDS.contains(&offset), "not the world's to keep");
    field(&fields, offset)
}

/// What one computer player's fields are derived from.
struct Fields<'s> {
    attributes: &'s [Attribute; ATTRIBUTE_COUNT],
    base: &'s [Attribute; ATTRIBUTE_COUNT],
    direct: &'s super::variables::Direct,
    /// `+0xba4`, as Set AI Variable's case 2 or the file left it, else the game's.
    difficulty: i32,
    favorites: [u32; 3],
    island_ms: u32,
    /// `+0xee8` less the clock.
    expansion: u32,
    /// Attribute 48's float as Set AI Variable wrote it into `+0xc40`, unsquared.
    retaliation: Option<f32>,
}

/// A signed word's bits.
fn bits(value: i32) -> u32 {
    let word = u32::from_ne_bytes(value.to_ne_bytes());
    assert_eq!(i32::from_ne_bytes(word.to_ne_bytes()), value, "the same bits");
    word
}

/// An integer slot of `attribute`.
fn integer(attribute: &Attribute, slot: Slot) -> i32 {
    assert!(slot != Third, "an integer slot");
    let value = if slot == First { attribute.first } else { attribute.second };
    assert!(slot == First || value == attribute.second, "the second");
    value
}

/// The field `source` fills from `attributes`, as its word.
fn sourced(attributes: &[Attribute; ATTRIBUTE_COUNT], source: Source) -> u32 {
    let attribute = |id: u8| {
        assert!(usize::from(id) < ATTRIBUTE_COUNT, "an attribute");
        &attributes[usize::from(id)]
    };
    let word = match source {
        Raw(Third, id) => attribute(id).third.to_bits(),
        Raw(slot, id) => bits(integer(attribute(id), slot)),
        Minutes(slot, id) => bits(integer(attribute(id), slot).wrapping_mul(MINUTE_MS)),
        Truncated(id) => bits(X87::load(attribute(id).third).truncate()),
        TruncatedMinutes(id) => {
            bits(X87::load(attribute(id).third).truncate().wrapping_mul(MINUTE_MS))
        }
        Squared(id) => {
            let float = attribute(id).third;
            (float * float).to_bits()
        }
        Hundredth(Third, id) => (X87::load(attribute(id).third) * 0.01f32).store().to_bits(),
        Hundredth(slot, id) => {
            let loaded = X87::load_double(f64::from(integer(attribute(id), slot)));
            (loaded * 0.01f32).store().to_bits()
        }
    };
    assert!(SOURCES.iter().any(|(_, s)| *s == source), "a source of the table");
    word
}

/// The drop-off distance `+0xe10`: Set AI Variable's case 14 writes it unrooted; else
/// attribute 14's first integer, its root in double precision stored as `f32` and rounded to
/// nearest (`fistp`), as `Initialize` leaves it (004320db).
fn drop_distance_field(fields: &Fields<'_>) -> u32 {
    if let Some(written) = fields.direct.drop_distance {
        return bits(written);
    }
    let squared = fields.attributes[14].first;
    #[allow(clippy::cast_possible_truncation, reason = "the original's fstp to f32")]
    let root = crate::scalar::sqrt_double(f64::from(squared)) as f32;
    let rounded = X87::load(root).round();
    assert!(squared < 0 || rounded >= 0, "a root");
    bits(rounded)
}

/// One of `direct`'s three-word fields at `at` (0 to 2), else the derived word.
fn direct_word(written: Option<[i32; 3]>, at: u16, derived: u32) -> u32 {
    assert!(at < 3, "three words");
    let word = written.map_or(derived, |words| bits(words[usize::from(at)]));
    assert!(written.is_some() || word == derived, "the derived word");
    word
}

/// The word `EEComputerPlayer::Save` writes for the field at `offset`.
fn field(fields: &Fields<'_>, offset: u16) -> u32 {
    let derived = || {
        let found = SOURCES.iter().find(|(at, _)| *at == offset);
        found.map_or(0, |(_, source)| sourced(fields.attributes, *source))
    };
    let direct = fields.direct;
    let word = match offset {
        0xba4 => bits(fields.difficulty),
        0xe10 => drop_distance_field(fields),
        0xee8 => fields.expansion,
        0xbac => fields.favorites[1],
        0xbb0 => fields.favorites[2],
        0xef0 => fields.island_ms,
        0xc40 => fields.retaliation.map_or_else(derived, f32::to_bits),
        // The later attacks' bounds: case 21's, else the table's attribute 19, which case 19
        // does not reach (`computer::variables`).
        0xcf8 => bits(direct.later_bounds.map_or(fields.base[19].first, |(low, _)| low)),
        0xcf4 => bits(direct.later_bounds.map_or(fields.base[19].second, |(_, high)| high)),
        0xc5c => direct.plan_seconds.map_or_else(derived, f32::to_bits),
        0xc3c => direct.siege_share.map_or_else(derived, f32::to_bits),
        0xeb0..=0xeb8 => direct_word(direct.replenish_ms, (offset - 0xeb0) / 4, derived()),
        0xebc..=0xec4 => {
            direct_word(direct.replenish_deathmatch_ms, (offset - 0xebc) / 4, derived())
        }
        0xe98..=0xea0 => direct_word(direct.town_guard_ms, (offset - 0xe98) / 4, derived()),
        0xea4..=0xeac => {
            direct_word(direct.town_guard_deathmatch_ms, (offset - 0xea4) / 4, derived())
        }
        _ => {
            assert!(SOURCES.iter().any(|(at, _)| *at == offset), "a field the table fills");
            derived()
        }
    };
    assert!((0xb8c..0xf08).contains(&offset), "a field of EEComputerPlayer");
    word
}

/// The tuning block (`EEComputerPlayer::Save` indices 10 to 159).
fn tuning(fields: &Fields<'_>, (world, slot): (&World<'_>, u8)) -> Tuning {
    use crate::world::{
        AI_ATTACK, AI_BUILD, AI_CHEAT, AI_DEFEND, AI_EXPLORE, AI_GATHER, AI_IGNORE,
    };
    let toggle = |bit: u8| u8::from(world.ai_toggle(slot, bit));
    let flags = [
        toggle(AI_BUILD),
        toggle(AI_CHEAT),
        toggle(AI_DEFEND),
        UNKEPT_TOGGLE,
        toggle(AI_EXPLORE),
        toggle(AI_GATHER),
        UNKEPT_TOGGLE,
        toggle(AI_ATTACK),
        toggle(AI_IGNORE),
    ];
    let tuning = Tuning {
        byte_efa: u8::from(world.gatherers[usize::from(slot)].fishing),
        words: WORDS.map(|offset| field(fields, offset)),
        flags,
        tail: TAIL.map(|offset| field(fields, offset)),
    };
    assert_eq!(tuning.tail[super::loaded::EXPANSION_WORD], fields.expansion, "the 16th");
    assert_eq!(tuning.tail[0], bits(fields.difficulty), "the difficulty first");
    tuning
}

impl Computers<'_> {
    /// Computer player `slot` as it stands: the world's once the computer players have
    /// stepped, else the fresh one with what a load holds for its first step put over it.
    fn standing(&self, world: &World<'_>, slot: u8) -> Option<Computer> {
        let at = usize::from(slot);
        assert!(at < PLAYER_COUNT_MAX, "a player slot");
        if let Some(computer) = world.computer_state.players[at] {
            return Some(computer);
        }
        let mut computer = self.fresh(at)?;
        if let Some(held) = world.computer_state.loaded[at] {
            held.apply(&mut computer);
        }
        assert_eq!(computer.player, slot, "its own slot");
        Some(computer)
    }

    /// Computer player `slot`'s part of its record (`EEComputerPlayer::Save` 0043ded9) from the
    /// world alone: `file`'s record with every field the port writes replaced, its lists made
    /// in `room`; `None` for a slot no computer plays. The fields still taken from `file` are
    /// listed in `notes/saved-games-format.md` 11.
    pub fn computer_record<'a>(
        &self,
        world: &World<'_>,
        slot: u8,
        (file, room): (&Saved<'a>, &'a mut [u8]),
    ) -> Result<Option<Saved<'a>>, scenario::Error> {
        let Some(computer) = self.standing(world, slot) else { return Ok(None) };
        let now = world.now_milliseconds();
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut difficulty = self.base_difficulty;
        let mut direct = super::variables::Direct::default();
        world.ai_variables.apply(slot, (&mut attributes, self.base), &mut difficulty, &mut direct);
        world.ai_variables.apply_record(slot, &mut attributes);
        let game = i32::try_from(super::variables::slot(self.base_difficulty)).expect("0 to 2");
        let favorites = world.favorites(slot);
        let favorite = |at: usize| favorites[at].map_or(FAVORITES_AT_FIRST[at], u32::from);
        let at = usize::from(slot);
        let fields = Fields {
            attributes: &attributes,
            base: self.base,
            direct: &direct,
            difficulty: world.ai_variables.difficulty(slot, game),
            favorites: [favorite(0), favorite(1), favorite(2)],
            island_ms: computer.island_ms,
            expansion: world.centers[at].expansion_ms.wrapping_sub(now),
            retaliation: world.ai_variables.float(slot, 48),
        };
        let mut pieces = crate::save_player::Pieces { rest: room };
        let mut saved = *file;
        computer.write_managers(world, now, (&mut saved, &mut pieces))?;
        saved.word_ba0 = 0;
        // The favourites' log (`+0xb6c`, pushed by each pick, 0043ff9d from 00430367, 00430492
        // and 004305bd) and the unit manager's units asked for by class with their sum
        // (`+0x124`, `+0x138`, kept by `RequestUnits` 0048fb70 and `TrainRequest` 0049014f), which
        // nothing but their own updates and the save reads: none (`notes/saved-games-format.md`
        // 11).
        saved.pairs = scenario::persist::List::EMPTY;
        (saved.civilization.pairs_d, saved.civilization.signed_d) =
            (scenario::persist::List::EMPTY, 0);
        saved.land_favorite = fields.favorites[0];
        saved.word_edc = computer.plan_ms;
        let hits = [computer.hit_building, computer.hit_citizen];
        saved.flags = [0, u8::from(hits[0]), u8::from(hits[1]), u8::from(computer.thought)];
        saved.word_ed8 = computer.attack_ms.wrapping_sub(now);
        saved.active = u8::from(world.ai_toggle(slot, crate::world::AI_ACTIVE));
        saved.tuning = tuning(&fields, (world, slot));
        saved.closing_word = field(&fields, 0xe94);
        saved.closing_flag = u8::from(computer.attacked_once);
        saved.closing = CLOSING.map(|offset| field(&fields, offset));
        assert_eq!(saved.closing[26], fields.favorites[1], "the sea favourite");
        assert!(slot != 0, "the world is no computer player");
        Ok(Some(saved))
    }
}

impl Computer {
    /// The managers' words the port keeps (the inverse of `Loaded::from_saved`): the
    /// civilization manager's own flags and timers, the resource manager's targets and demand,
    /// the activities, the defense commander's timers, the personnel's pool and the explorers.
    fn write_managers<'a>(
        &self,
        world: &World<'_>,
        now: u32,
        (saved, pieces): (&mut Saved<'a>, &mut crate::save_player::Pieces<'a>),
    ) -> Result<(), scenario::Error> {
        let activity = |bit: u16| u8::from(self.activities >> bit & 1 == 1);
        let since = |ms: u32| ms.wrapping_sub(now);
        let civilization = &mut saved.civilization;
        let flags_e = civilization.flags_e;
        civilization.flags_e =
            [u8::from(self.updated), u8::from(self.waiting), flags_e[2], u8::from(self.advancing)];
        let no_epoch = self.epoch_ms > super::loaded::NO_EPOCH_ABOVE;
        civilization.word_e = if no_epoch { self.epoch_ms } else { since(self.epoch_ms) };
        // The constructor sets `+0x79`, which the first update clears as it times the epoch.
        civilization.flag_e = u8::from(self.retime || !self.updated);
        civilization.word_f = self.counts_ms;
        // The save sets `+0x74` before it writes it (`EECPCivilizationManager::Save_0046dc72`).
        civilization.flags_f = [1, activity(0), activity(4)];
        let upgrades = self.upgrades;
        let none = u32::MAX;
        civilization.words_f =
            [upgrades.town.unwrap_or(none), since(upgrades.town_ms), since(self.houses_ms)];
        civilization.words_h = [upgrades.capitol.unwrap_or(none), since(upgrades.capitol_ms)];
        civilization.flag_h = activity(9);
        // The resource manager's first update done (`+0x187`); its drop-site lists `+0x04`, the
        // bytes `+0x180..+0x186` and the timers `+0x170..+0x17c` are written empty: a load clears
        // `+0x187` (`FUN_0048c977`), so the first update lists the sites and arms the timers
        // again, and the bytes have no reader found. The port keeps no timer but the idle
        // return's, whose phase is not the original's (`notes/saved-games-format.md` 11).
        let gatherers = &world.gatherers[usize::from(self.player)];
        civilization.lists_a = [scenario::persist::List::EMPTY; 7];
        civilization.flags_a = [0, 0, 0, 0, 0, 0, 0, u8::from(gatherers.built), 0];
        civilization.tail_a = [0; 4];
        civilization.flags_a[8] = activity(1);
        civilization.flag_c = activity(2);
        civilization.flag_d = activity(3);
        civilization.words_a = self.targets;
        civilization.signed_a[2..].copy_from_slice(&self.demand);
        civilization.place_word = since(self.build_ms);
        let combat = &mut saved.combat;
        combat.aid_flag = activity(6);
        combat.flags[1] = activity(8);
        (combat.aid_word, combat.aid_tail) = (self.defense_ms, self.replenish_ms);
        combat.aid_last = self.ships_ms;
        let pool = &world.personnel[usize::from(self.player)];
        combat.words[1] = pool.sub_group_counter();
        let pairs = pool.entries().iter().map(|(class, id)| [u32::from(*class), *id]);
        combat.pairs = pieces.gather(pairs)?;
        world.write_marks(self.player, combat, pieces)?;
        // The tasks at hostile targets have no reader (`computer::tasks`): none.
        combat.tasks = world.write_tasks(self.player, pieces)?;
        combat.hostile_tasks = scenario::persist::List::EMPTY;
        world.write_research(
            (self.player, if self.research_ms == u32::MAX { 0 } else { self.research_ms }),
            civilization_of(saved),
            pieces,
        )?;
        world.write_walls((self.player, now), civilization_of(saved), pieces)?;
        saved.groups = world.written_centers(self.player, pieces)?;
        self.write_requests(world, civilization_of(saved), pieces)?;
        world.write_personnel(
            self.player,
            (&mut saved.combat, &mut saved.exploration_list),
            pieces,
        )?;
        saved.exploration_flags[1] = activity(7);
        saved.explored = pieces.gather(self.explorers.units().iter().copied())?;
        assert!(self.player != 0, "the world is no computer player");
        assert!(saved.explored.count() as usize <= super::explore::EXPLORERS_MAX, "bounded");
        Ok(())
    }
}

/// The civilization manager of a record.
fn civilization_of<'r, 'a>(
    saved: &'r mut Saved<'a>,
) -> &'r mut scenario::computer_fields::CivilizationManager<'a> {
    let civilization = &mut saved.civilization;
    assert!(civilization.flags_a.len() == 9, "the resource manager's flags");
    assert!(civilization.lists_c.len() == usize::from(crate::techs::EPOCH_COUNT), "an epoch each");
    civilization
}

impl World<'_> {
    /// The combat manager's wonder marks and the cells its citizens were hit in, as
    /// [`World::load_combat_marks`] takes them: the wonder target pending (`+0x60`), the enemy
    /// winning by wonders (`+0x61`), the next check's time (the list at `+0x34`) and the map at
    /// `+0x04`.
    fn write_marks<'a>(
        &self,
        player: u8,
        combat: &mut scenario::computer_fields::CombatManager<'a>,
        pieces: &mut crate::save_player::Pieces<'a>,
    ) -> Result<(), scenario::Error> {
        let flags = self.combat.wonders.flags[usize::from(player)];
        (combat.flags[0], combat.flag) = (u8::from(flags.pending), u8::from(flags.winning));
        let check = flags.check_ms.into_iter();
        combat.list_a = pieces.gather(check)?;
        let cells = self.combat.hits.cells(player).iter();
        let cells = cells.map(|c| [i32::from(c.x), i32::from(c.y), i32::from(c.count)]);
        combat.list_b = pieces.gather(cells)?;
        assert!(combat.list_a.count() <= 1, "one check at most");
        assert!(player != 0, "the world answers no attack");
        Ok(())
    }

    /// The research manager's lists as `World::loaded_research` takes them: the candidates by
    /// tech id, the queue filed into the fourteen lists as each tech waits
    /// (`research::queue_of`: an epoch in the list of the one before, or a load would never start
    /// it, the walk going up to the player's epoch), the timer `+0x110`
    /// (absolute; 0 before the first update arms it, which a load's first update does again,
    /// `FUN_00486a74`, as its flag `+0x118` is not saved) and the epoch the candidates were built for (-1 before the first rebuild).
    fn write_research<'a>(
        &self,
        (player, timer): (u8, u32),
        civilization: &mut scenario::computer_fields::CivilizationManager<'a>,
        pieces: &mut crate::save_player::Pieces<'a>,
    ) -> Result<(), scenario::Error> {
        let research = &self.research[usize::from(player)];
        let techs = self.rules.techs;
        let id = |at: &u16| techs[usize::from(*at)].id;
        let candidates = research.candidates[..usize::from(research.count)].iter().map(id);
        civilization.list_c = pieces.gather(candidates)?;
        let queue = &research.queue[..usize::from(research.queued)];
        for (epoch, list) in (0u8..).zip(civilization.lists_c.iter_mut()) {
            let filed = queue.iter().filter(|at| {
                let tech = &techs[usize::from(**at)];
                super::research::queue_of(tech).unwrap_or(tech.epoch) == epoch
            });
            *list = pieces.gather(filed.map(id))?;
        }
        civilization.word_c = timer;
        civilization.signed_c =
            if research.epoch == super::research::UNBUILT { -1 } else { i32::from(research.epoch) };
        assert!(research.queued as usize <= super::research::QUEUED_MAX, "a bounded queue");
        assert!(player != 0, "the world researches nothing");
        Ok(())
    }

    /// The wall manager's part as `World::loaded_walls` takes it: the pairs of a building and a
    /// hostile player, the pieces still to build, the gate's tile and the line laid, and the
    /// timer less the clock.
    fn write_walls<'a>(
        &self,
        (player, now): (u8, u32),
        civilization: &mut scenario::computer_fields::CivilizationManager<'a>,
        pieces: &mut crate::save_player::Pieces<'a>,
    ) -> Result<(), scenario::Error> {
        let walls = &self.walls[usize::from(player)];
        let pairs = walls.pairs[..usize::from(walls.count)].iter();
        civilization.pairs_g = pieces.gather(pairs.map(|p| [p.building, u32::from(p.enemy)]))?;
        let laid = walls.pieces[..usize::from(walls.piece_count)].iter().copied();
        civilization.list_g = pieces.gather(laid)?;
        let tile = |(x, y): (u16, u16)| [i32::from(x), i32::from(y)];
        civilization.tiles_g = [tile(walls.gate), tile(walls.line[0]), tile(walls.line[1])];
        civilization.tail_g = walls.next_ms.wrapping_sub(now);
        assert!(usize::from(walls.count) <= super::walls::PAIRS_MAX, "a bounded list");
        assert!(player != 0, "the world builds no walls");
        Ok(())
    }

    /// The resource centers as `World::loaded_centers` takes them (`EECPResourceCenter::Save`):
    /// each one's sites by id, its drop site (-1 for none) and its enabled byte.
    fn written_centers<'a>(
        &self,
        player: u8,
        pieces: &mut crate::save_player::Pieces<'a>,
    ) -> Result<
        scenario::persist::List<'a, scenario::computer_fields::ComputerGroup<'a>>,
        scenario::Error,
    > {
        use scenario::computer_fields::ComputerGroup;
        let centers = &self.centers[usize::from(player)];
        #[allow(clippy::large_stack_arrays, reason = "a player's centers, once a save")]
        let mut groups = [ComputerGroup::blank(); super::centers::CENTERS_MAX];
        for (group, center) in groups.iter_mut().zip(&centers.centers[..usize::from(centers.count)])
        {
            let sites = center.sites[..usize::from(center.site_count)].iter();
            let units = pieces.gather(sites.map(|site| site & 0x00ff_ffff))?;
            let word = if center.drop == 0 { u32::MAX } else { center.drop };
            *group = ComputerGroup { units, word, flag: u8::from(center.enabled) };
        }
        let written = pieces.gather(groups[..usize::from(centers.count)].iter().copied())?;
        assert_eq!(written.count(), u32::from(centers.count), "a group a center");
        assert!(player != 0, "the world gathers nothing");
        Ok(written)
    }
}

impl Computer {
    /// The build manager's fourteen queues and the unit manager's fourteen request lists from
    /// the port's one request list, as `with_requests` in `computer::loaded` takes them: each
    /// building entry a class and its tile, each unit request a class, its count, its area and
    /// its town, filed by the epoch of the class's tech (the first list for a class with none),
    /// in the list's order; and the base's tile after the queues.
    fn write_requests<'a>(
        &self,
        world: &World<'_>,
        civilization: &mut scenario::computer_fields::CivilizationManager<'a>,
        pieces: &mut crate::save_player::Pieces<'a>,
    ) -> Result<(), scenario::Error> {
        use scenario::computer_fields::{ClassEntry, Spot};
        let requests = &self.requests[..usize::from(self.request_count)];
        let epoch_of = |request: &&super::Request| request.queue(world).unwrap_or(0);
        for (epoch, (places, classes)) in
            (0u8..).zip(civilization.places.iter_mut().zip(civilization.classes.iter_mut()))
        {
            let filed = requests.iter().filter(|r| epoch_of(r) == epoch);
            let buildings = filed.clone().filter(|r| r.building).map(|r| Spot {
                tile: [i32::from(r.class), i32::from(r.spot.0)],
                word: u32::from(r.spot.1),
            });
            *places = pieces.gather(buildings)?;
            let units = filed.filter(|r| !r.building).map(|r| ClassEntry {
                class: u32::from(r.class),
                word: u32::from(r.count),
                half: r.spot.1,
                signed: i32::from(r.spot.0),
            });
            *classes = pieces.gather(units)?;
        }
        let (x, y) = super::gatherers::base_point(world, self);
        civilization.place_tile = [x, y];
        assert!(usize::from(self.request_count) <= super::REQUESTS_MAX, "a bounded list");
        assert!(self.player != 0, "the world builds nothing");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::world::tests::Fixture;
    use scenario::persist::Field;
    extern crate std;
    use std::vec;

    /// A queued epoch is saved in the list of the epoch before it and a research tech in the one
    /// its thousands name (00485f57), as NeoEE's save of the game rich 962 at tick 5,000 has epoch
    /// 9 in list 8; filed under its own epoch, a load would leave it waiting for itself.
    #[test]
    fn a_queued_epoch_is_saved_in_the_list_before_its_own() {
        let mut fixture = Fixture::new();
        let base = *fixture.techs.iter().find(|t| t.id == 9100).unwrap();
        fixture.techs.retain(|t| t.id != 9);
        fixture.techs.push(crate::techs::Tech { id: 9, epoch: 9, ..base });
        fixture.techs.sort_by_key(|t| t.id);
        let place = |id| u16::try_from(fixture.techs.iter().position(|t| t.id == id).unwrap());
        let [epoch, tech] = [9, 9100].map(|id| place(id).unwrap());
        let mut world = fixture.world(4);
        world.research[1].queue[..2].copy_from_slice(&[epoch, tech]);
        world.research[1].queued = 2;
        let mut room = vec![0u8; 1 << 12];
        let mut pieces = crate::save_player::Pieces { rest: &mut room };
        let mut record = scenario::computer_fields::CivilizationManager::blank();
        world.write_research((1, 0), &mut record, &mut pieces).unwrap();
        for (list, saved) in record.lists_c.iter().enumerate() {
            let held: vec::Vec<i32> = saved.iter().collect();
            let expected = if list == 8 { vec![9, 9100] } else { vec![] };
            assert_eq!(held, expected, "list {list}");
        }
    }
}
