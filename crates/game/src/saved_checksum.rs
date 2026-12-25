//! The saved game's checksum (`notes/players.md` 16): the word of a scenario's or saved game's
//! checksum chunk, which `FUN_0054020b` computes as a game is saved and
//! `ReportChecksumComparison_0053bb63` computes again after a load, to print "Game state
//! checksum = %u" and "wrong checksum" to the debug output. Nothing else reads it: it is not the
//! lockstep sum the peers compare ([`World::original_checksum`], `notes/parity.md`), and a
//! mismatch stops nothing.
//!
//! `ESChecksum` (`Low-Level Engine.dll`) out of verbose mode, as every save makes it
//! (`EEPChecksum(0)`), keeps one entry and adds every named term into it
//! (`ESChecksum::AddChecksum` 1001cfb7 and 1001d008), so the word is the wrapping sum of:
//!
//! - per player of the world's array, in slot order (`RTSWorld::AddChecksum` 0053b7e9 calls
//!   each one's slot 4, `EEPlayer::AddChecksum` 005568b6, for the person and the computers
//!   alike), [`World::player_saved_checksum`];
//! - the map's term, which adds nothing (`EEMap`'s slot 0, 0054aa13, calls the empty 006048ab);
//! - "RTSWorld", the world's player count (`+0xcc`);
//! - "EEWorld", the map seed (`DAT_0091977c + 0x54`, `EEWorld::AddChecksum` 0052e5ac), which a
//!   saved game also keeps as its kind-2 chunk.
//!
//! Beside it, the other word of a player only a save reads: its tally (`+0xb0c`,
//! [`World::gained_tally`]).

use crate::world::{PLAYER_COUNT_MAX, World};

/// The longest name [`name_checksum`] takes: the scenario reader's bound on a string.
const NAME_BYTES_MAX: usize = 1 << 16;

/// A name's term (`UWideString::GetChecksum` 1008106c, "UWideString (%s)"): each byte, signed,
/// times its place plus two, summed, then times the length, all in wrapping 32-bit arithmetic.
pub fn name_checksum(name: &[u8]) -> u32 {
    assert!(name.len() <= NAME_BYTES_MAX, "the edge bounds a name");
    let mut sum = 0u32;
    for (place, byte) in (2u32..).zip(name) {
        // `movsx`: the byte is a signed char.
        let signed = u32::from_le_bytes(i32::from(i8::from_le_bytes([*byte])).to_le_bytes());
        sum = sum.wrapping_add(signed.wrapping_mul(place));
    }
    let length = u32::try_from(name.len()).expect("bounded above");
    let term = length.wrapping_mul(sum);
    assert!(!name.is_empty() || term == 0, "an empty name adds nothing");
    term
}

impl World<'_> {
    /// `EEPlayer::AddChecksum` (005568b6) for `player`, whose name is `name` (the presentation
    /// keeps names, not the world): `RTSPlayer::AddChecksum` (0055fa5c) first, the name's term
    /// ([`name_checksum`], of `+0x24`), "RTSPlayer HashChecksum" 0, and "RTSPlayer" the unit
    /// count (`+0x460`) plus ten times the player number (`+0x45c`) plus the next serial
    /// (`+0x458`); then the tech tree's ([`World::tech_tree_checksum`]); then "EEPlayer", the
    /// seven stockpile words (`+0xaf0`) plus the population of its added units (`+0xb10`).
    pub fn player_saved_checksum(&self, player: u8, name: &[u8]) -> u32 {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let units = self.player_unit_count(player);
        let serial = self.serials[usize::from(player)];
        let roster = units.wrapping_add(u32::from(player) * 10).wrapping_add(serial);
        let stockpile = self.players[usize::from(player)]
            .stockpile
            .iter()
            .fold(0u32, |sum, s| sum.wrapping_add(u32::from_le_bytes(s.to_le_bytes())));
        let own = stockpile.wrapping_add_signed(self.population_added(player));
        let sum = name_checksum(name)
            .wrapping_add(roster)
            .wrapping_add(self.tech_tree_checksum(player))
            .wrapping_add(own);
        assert!(units <= self.unit_count + self.listed_point_count(player), "the player's list");
        sum
    }

    /// `player`'s tally (`EEPlayer+0xb0c`, saved before the stockpile): `OnUnitGained` (00555ce7)
    /// adds a gained unit's class tally (`class+0x594`) and `OnUnitKilled` (0055c397) takes it
    /// off again unless the unit is a building not yet finished, which was never gained;
    /// `Reset` zeroes it, and nothing but `EEPlayer::Save` (0055aaa8) reads it. So it is the sum
    /// over the player's living finished units, derived here as the original's sum stands.
    pub fn gained_tally(&self, player: u8) -> u32 {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let gained = self.units().iter().filter(|u| u.owner == player && u.alive && !u.foundation);
        let (mut tally, mut count) = (0u32, 0u32);
        for unit in gained {
            let each = self.class_of(unit).gained_tally;
            tally = tally.wrapping_add(u32::from_le_bytes(each.to_le_bytes()));
            count += 1;
        }
        assert!(count <= self.unit_count, "units of the table");
        assert!(count > 0 || tally == 0, "nothing gained, nothing tallied");
        tally
    }

    /// The checksum chunk's word (`EEWorld::AddChecksum` 0052e5ac into a fresh `EEPChecksum`):
    /// [`World::player_saved_checksum`] for each of the first `names.len()` player slots (the
    /// world's player count, `RTSWorld+0xcc`, which also enters as "RTSWorld"), then the map
    /// seed. A slot the original holds no player in adds nothing: its name is `None`.
    pub fn saved_game_checksum(&self, names: &[Option<&[u8]>], map_seed: u32) -> u32 {
        assert!(names.len() <= PLAYER_COUNT_MAX, "a player per slot");
        let mut sum = 0u32;
        for (player, name) in (0u8..).zip(names) {
            if let Some(name) = name {
                sum = sum.wrapping_add(self.player_saved_checksum(player, name));
            }
        }
        let count = u32::try_from(names.len()).expect("at most the slots");
        let total = sum.wrapping_add(count).wrapping_add(map_seed);
        assert!(count <= u32::try_from(PLAYER_COUNT_MAX).expect("small"), "the world's count");
        total
    }

    /// The checksum chunk a save writes (`FUN_0054020b` fills a fresh `EEPChecksum(0)` through
    /// `EEWorld::AddChecksum` 0052e5ac, and `EEPChecksum::Save` 0053d67e writes it): the verbose
    /// byte 0 and, out of verbose mode, one entry with an empty name holding
    /// [`World::saved_game_checksum`] of `names` and `map_seed`. Returns the bytes written.
    pub fn write_saved_checksum(
        &self,
        names: &[Option<&[u8]>],
        map_seed: u32,
        out: &mut [u8],
    ) -> Result<u32, scenario::Error> {
        let word = self.saved_game_checksum(names, map_seed);
        let empty: &[u8] = &[];
        let written = scenario::small::write_checksums(0, &mut [(empty, word)].into_iter(), out)?;
        assert_eq!(written, 5 + 5 + 4, "a byte, a count, an empty name and a word");
        assert_eq!(out[..5], [0, 1, 0, 0, 0], "not verbose, one entry");
        Ok(written)
    }
}

#[cfg(test)]
mod tests;
