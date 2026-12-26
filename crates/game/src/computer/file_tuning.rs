//! A computer player's tuning as its file has it.
//!
//! `EEComputerPlayer`'s constructor copies the attributes of `dbcpbehavior` into the player's
//! fields (`Initialize` 00431697, called by 0042f57a and 0042f61b alone), and then
//! `EEComputerPlayer::Load` (004321de) reads those fields back from the file, a scenario's as a
//! saved game's: the tuning block and the closing words. So a scenario's computer players play
//! by the table of the day it was made, and by what its author chose in the editor (the
//! citizens' share, `+0xbdc`), not by the table installed. Probed in NeoEE on a campaign map:
//! its computer players want 11 citizens of a cap of 65, and 26 of 70, where the installed
//! table's 0.45 gives 29 and 32.
//!
//! The building types' desired numbers and caps are the exception: they are read back as the rest
//! are, but the game plays by the copies the civilization manager took from the table as it was
//! made, before the load (`Variables::put_slot`).
//!
//! The port derives the fields from the attributes where it reads them, so what a file changes
//! is kept as Set AI Variable's writes are (`computer::variables`): the slots that differ from
//! the table, per player.

use super::saved_record::{from_table, saved_words, slot_from};
use super::{ATTRIBUTE_COUNT, Attribute};
use crate::world::{PLAYER_COUNT_MAX, World};
use scenario::computer_fields::Computer as Saved;

/// The fields the world keeps and a load takes elsewhere: the difficulty, the expansion time,
/// the sea and air favourites and the island time (`computer::loaded`).
pub(super) const WORLD_FIELDS: [u16; 5] = [0xba4, 0xee8, 0xbac, 0xbb0, 0xef0];
/// The fields with a word for each difficulty that the attributes hold in minutes, by the
/// first: a file's may be any number of milliseconds.
const TRIPLES: [u16; 4] = [0xeb0, 0xebc, 0xe98, 0xea4];

/// What a file's tuning came to: the fields that differ from the table's, and of those the ones
/// the port cannot hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tuned {
    pub changed: u32,
    pub lost: u32,
}

impl World<'_> {
    /// Each computer player's tuning from the players chunk of a scenario or saved game, over
    /// `table`, the attributes installed. After the load, which says who is a computer.
    pub fn restore_tuning(
        &mut self,
        players_chunk: &[u8],
        table: &[Attribute; ATTRIBUTE_COUNT],
    ) -> Result<Tuned, scenario::Error> {
        let chunk = scenario::players_fields::read(players_chunk)?;
        let mut tuned = Tuned::default();
        for (slot, player) in (0u8..).zip(chunk.players.iter()) {
            let Some(saved) = player.computer.as_ref() else { continue };
            let known = usize::from(slot) < PLAYER_COUNT_MAX && self.player(slot).is_some();
            if slot == 0 || !known || self.seated >> slot & 1 == 1 {
                continue;
            }
            let one = self.tune(slot, saved, table);
            tuned.changed += one.changed;
            tuned.lost += one.lost;
        }
        assert!(tuned.lost <= tuned.changed, "of those that differ");
        assert!(!self.ai_variables.lists(0), "the world is no computer player");
        Ok(tuned)
    }

    fn tune(&mut self, slot: u8, saved: &Saved<'_>, table: &[Attribute; ATTRIBUTE_COUNT]) -> Tuned {
        let words = saved_words(saved);
        let word =
            |field: u16| words.iter().find(|(at, _)| *at == field).map_or(0, |(_, word)| *word);
        let differs = |field: u16| word(field) != from_table(table, field);
        let mut tuned = Tuned::default();
        for (field, value) in words {
            if WORLD_FIELDS.contains(&field) || !differs(field) {
                continue;
            }
            tuned.changed += 1;
            // A triple is kept whole, by its first field; the later attacks' bounds as a pair.
            let first = TRIPLES.iter().copied().find(|at| (*at..at + 12).contains(&field));
            let kept = match (field, first) {
                (_, Some(at)) => {
                    let three = [word(at), word(at + 4), word(at + 8)];
                    self.ai_variables.put_field(slot, at, three)
                }
                (0xcf8 | 0xcf4, _) => {
                    let pair = [word(0xcf8), word(0xcf4), 0];
                    self.ai_variables.put_field(slot, 0xcf8, pair)
                }
                (0xe10 | 0xc5c | 0xc3c, _) => {
                    let finite = field == 0xe10 || f32::from_bits(value).is_finite();
                    finite && self.ai_variables.put_field(slot, field, [value, 0, 0])
                }
                _ => match slot_from(field, value) {
                    Some((id, at)) => {
                        self.ai_variables.put_slot(slot, id, at);
                        true
                    }
                    None => false,
                },
            };
            tuned.lost += u32::from(!kept);
        }
        assert!(tuned.lost <= tuned.changed, "of those that differ");
        assert!(tuned.changed as usize <= words.len(), "a field once");
        tuned
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::computer::variables::{Direct, Values, Variables};
    use crate::computer::{Difficulty, tests::attributes};
    use scenario::persist::Field;

    /// A blank record holding what the table leaves in every field, with `changes` over it.
    fn record(table: &[Attribute; ATTRIBUTE_COUNT], changes: &[(u16, u32)]) -> Saved<'static> {
        let mut saved = Saved::blank();
        let places = saved_words(&saved).map(|(field, _)| field);
        for (at, field) in places.into_iter().enumerate() {
            let changed = changes.iter().find(|(to, _)| *to == field).map(|(_, word)| *word);
            let word = changed.unwrap_or_else(|| {
                if WORLD_FIELDS.contains(&field) { 0 } else { from_table(table, field) }
            });
            // The record's order: the closing word, the block's words and tail, the closing 32.
            let (words, tail) = (saved.tuning.words.len(), saved.tuning.tail.len());
            match at.checked_sub(1) {
                None => saved.closing_word = word,
                Some(at) if at < words => saved.tuning.words[at] = word,
                Some(at) if at < words + tail => saved.tuning.tail[at - words] = word,
                Some(at) => saved.closing[at - words - tail] = word,
            }
        }
        saved
    }

    /// A record as the table leaves it sets nothing. One with fields of its own changes just the
    /// attributes behind them, each kind of field: a float as it is (the citizens' share), whole
    /// minutes, a hundredth, a truncated float, the pair of the later attacks' bounds apart from
    /// the first attack's, and the replenish times as milliseconds.
    #[test]
    fn a_file_s_tuning_stands_over_the_table() {
        let table = attributes();
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        let same = world.tune(1, &record(&table, &[]), &table);
        assert_eq!((same, world.ai_variables.lists(1)), (Tuned::default(), false), "the table's");
        let share = 0.17f32.to_bits();
        let changes = [
            (0xbdc, share),
            (0xcc0, 7 * 60_000),
            (0xc64, 0.25f32.to_bits()),
            (0xd9c, 9),
            (0xcf8, 11),
            (0xcf4, 12),
            (0xeb4, 1234),
        ];
        let tuned = world.tune(1, &record(&table, &changes), &table);
        assert_eq!(tuned, Tuned { changed: 7, lost: 0 }, "all of them held");
        let (mut own, mut level) = (table, Difficulty::Medium);
        let mut direct = Direct::default();
        world.ai_variables.apply(1, (&mut own, &table), &mut level, &mut direct);
        assert_eq!(own[3].third.to_bits(), share, "the citizens' share");
        assert_eq!((own[4].first, own[12].first), (7, 25), "minutes, and hundredths");
        // A building's cap goes back to the file, and the table's is played by, until an effect
        // sets both.
        assert_eq!(own[36], table[36], "the table's");
        world.ai_variables.apply_record(1, &mut own);
        assert_eq!((own[36].first, own[36].third.to_bits()), (table[36].first, 9.0f32.to_bits()));
        let values = Values { first: 3, second: 0, float: 4.0 };
        assert!(world.ai_variables.set(1, 36, values, (1, 0)), "the case writes it");
        world.ai_variables.apply(1, (&mut own, &table), &mut level, &mut direct);
        assert_eq!((own[36].first, own[36].third.to_bits()), (3, 4.0f32.to_bits()), "the effect's");
        assert_eq!(direct.later_bounds, Some((11, 12)), "the later attacks'");
        assert_eq!((own[19].first, own[19].second), (table[19].first, table[19].second));
        let kept = |at: u16| i32::from_ne_bytes(from_table(&table, at).to_ne_bytes());
        assert_eq!(direct.replenish_ms, Some([kept(0xeb0), 1234, kept(0xeb8)]), "raw");
    }

    /// A word that no value of its attribute would leave is counted, not kept: a time that is no
    /// whole number of minutes, and a float that is no number.
    #[test]
    fn a_word_no_attribute_leaves_is_counted() {
        let table = attributes();
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        let changes = [(0xcc0, 61_000), (0xbdc, f32::NAN.to_bits())];
        let tuned = world.tune(1, &record(&table, &changes), &table);
        assert_eq!(tuned, Tuned { changed: 2, lost: 2 });
        assert!(!world.ai_variables.lists(1), "nothing set");
    }

    /// A building's numbers from a file come back from a saved game as what they are, the
    /// record's alone; the same mark on another attribute is refused.
    #[test]
    fn a_file_s_building_numbers_are_saved_as_the_record_s() {
        let table = attributes();
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        let tuned = world.tune(1, &record(&table, &[(0xe64, 12)]), &table);
        assert_eq!(tuned, Tuned { changed: 1, lost: 0 });
        let mut words = std::vec::Vec::new();
        world.ai_variables.visit(&mut |word| words.push(word));
        let read = |words: &[u32]| {
            let mut left = words.iter().copied();
            Variables::read(&mut || left.next())
        };
        assert_eq!(read(&words), Some(world.ai_variables), "as it was");
        let mut own = table;
        world.ai_variables.apply_record(1, &mut own);
        assert_eq!((own[41].first, own[41].third), (12, table[41].third), "the Farm's");
        // Player 1's first override: the world's two words, the player's two, then the key.
        assert_eq!(words[4] & 0xff, 41, "the Farm's key");
        words[4] = words[4] & !0xff | 43;
        assert_eq!(read(&words), None, "no building's");
    }
}
