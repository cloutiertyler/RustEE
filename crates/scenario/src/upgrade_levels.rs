//! A player's level of one stat of one class, read and changed in an unpacked players chunk
//! (`crate::players`), as the scenario editor's status box changes it
//! (`ChangeUpgradeLevel_0055c0e0` with its last argument, for which `EEPlayer::Save` 0055aaa8
//! writes every class's record). A class the chunk lists no record for stands at level 1, and
//! gets a record, in its place among the others, when it changes.

use crate::persist::{Reader, Run};
use crate::players::{find_player, put_word};
use crate::players_fields::Upgrade;
use crate::{Error, index, persist::Field};

/// The stats a class has levels of.
pub const STATS: u8 = 16;
/// The most bytes a record of a class with no name takes: its id, the empty name, sixteen
/// levels and the last word.
const RECORD_BYTES: usize = 4 + 5 + 4 * 16 + 4;

/// Where a class's record is, or would go.
struct Found {
    /// Where the count of records is, and the count.
    count_at: u32,
    count: u32,
    /// Where the class's levels start, when it has a record.
    levels_at: Option<u32>,
    /// Where the first record of a higher class starts, or the end of the records.
    place: u32,
}

fn find(chunk: &[u8], player: u32, class: u32) -> Result<Option<Found>, Error> {
    let Some(count_at) = find_player(chunk, player)?.map(|p| p.upgrades_at) else {
        return Ok(None);
    };
    let word = |at: u32| {
        let bytes = chunk.get(index(at)..index(at) + 4).ok_or(Error::Malformed)?;
        Ok(u32::from_le_bytes(bytes.try_into().expect("four bytes")))
    };
    let count = word(count_at)?;
    assert!(count <= crate::players::UPGRADE_COUNT_MAX, "the chunk was read");
    let mut found = Found { count_at, count, levels_at: None, place: count_at + 8 };
    let mut at = count_at + 8;
    let mut passed = false;
    for _ in 0..count {
        let mut reader = Reader::new(&chunk[index(at)..]);
        let mut record = Upgrade::blank();
        record.persist(&mut reader)?;
        let bytes = crate::persist::measure(&record)?;
        passed |= record.class_id > class;
        if record.class_id == class && found.levels_at.is_none() {
            found.levels_at = Some(at + bytes - 4 * 17);
        }
        at += bytes;
        if !passed {
            found.place = at;
        }
    }
    assert!(found.place <= at && index(at) <= chunk.len(), "inside the records");
    Ok(Some(found))
}

/// Player `player`'s level of `stat` for class `class`, 1 for a class with no record; `None`
/// when the chunk has no such player.
pub fn level(chunk: &[u8], player: u32, class: u32, stat: u8) -> Result<Option<i32>, Error> {
    if stat >= STATS {
        return Err(Error::Malformed);
    }
    let Some(found) = find(chunk, player, class)? else { return Ok(None) };
    let Some(levels_at) = found.levels_at else { return Ok(Some(1)) };
    let at = index(levels_at) + 4 * usize::from(stat);
    let bytes = chunk[at..at + 4].try_into().expect("four bytes");
    assert!(found.count > 0, "a record was found");
    assert!(levels_at > found.count_at, "after the count");
    Ok(Some(i32::from_le_bytes(bytes)))
}

/// Writes the chunk with player `player`'s level of `stat` for class `class` at `level` into
/// `out`, which must have room for the chunk and [`GROWTH_MAX`] more bytes, and returns its
/// length, or `None` when the chunk has no such player.
pub fn set_level(
    chunk: &[u8],
    (player, class, stat): (u32, u32, u8),
    level: i32,
    out: &mut [u8],
) -> Result<Option<u32>, Error> {
    if stat >= STATS {
        return Err(Error::Malformed);
    }
    let Some(found) = find(chunk, player, class)? else { return Ok(None) };
    let grown = if found.levels_at.is_some() { 0 } else { RECORD_BYTES };
    let length = chunk.len() + grown;
    let target = out.get_mut(..length).ok_or(Error::OutputSmall)?;
    if let Some(levels_at) = found.levels_at {
        target.copy_from_slice(chunk);
        put_word(target, levels_at + 4 * u32::from(stat), u32::from_le_bytes(level.to_le_bytes()));
    } else {
        if found.count >= crate::players::UPGRADE_COUNT_MAX {
            return Err(Error::Malformed);
        }
        let mut record = Upgrade { class_id: class, levels: [1; 16], ..Upgrade::blank() };
        record.levels[usize::from(stat)] = level;
        let place = index(found.place);
        target[..place].copy_from_slice(&chunk[..place]);
        let records = [record];
        let written = Run::encode(&records, &mut target[place..place + grown])?;
        assert_eq!(written.count(), 1, "one record");
        target[place + grown..].copy_from_slice(&chunk[place..]);
        put_word(target, found.count_at, found.count + 1);
    }
    assert_eq!(self::level(target, player, class, stat)?, Some(level), "it reads back");
    Ok(Some(u32::try_from(length).expect("a chunk's length")))
}

/// The most bytes a change adds to the chunk.
pub const GROWTH_MAX: u32 = 77;
const _: () = assert!(GROWTH_MAX as usize == RECORD_BYTES);

#[cfg(test)]
mod tests {
    extern crate std;

    use super::{GROWTH_MAX, level, set_level};
    use std::vec;
    use std::vec::Vec;

    /// `chunk` with a level set, asserting that it still reads whole.
    fn set(chunk: &[u8], class: u32, stat: u8, to: i32) -> Vec<u8> {
        let mut out = vec![0u8; chunk.len() + GROWTH_MAX as usize];
        let length = set_level(chunk, (0, class, stat), to, &mut out).unwrap().unwrap();
        out.truncate(length as usize);
        crate::players::read(&out, &mut |_| {}, &mut |_| {}).expect("the chunk reads");
        out
    }

    /// A class with no record gets one among the others by its id, the other stats at level 1;
    /// one with a record keeps its place, its length and everything else.
    #[test]
    fn a_level_is_changed_and_a_record_made() {
        let chunk = crate::players::tests::empty_chunk();
        assert_eq!(level(&chunk, 0, 32, 9), Ok(Some(1)), "no record is level 1");
        assert_eq!(level(&chunk, 3, 32, 9), Ok(None), "no such player");
        assert!(level(&chunk, 0, 32, 16).is_err(), "no such stat");
        let one = set(&chunk, 32, 9, 4);
        assert_eq!(one.len(), chunk.len() + GROWTH_MAX as usize, "one record more");
        let three = set(&set(&one, 70, 1, 2), 7, 1, 3);
        let read = crate::players_fields::read(&three).unwrap();
        let world = read.players.iter().next().unwrap();
        let classes: Vec<u32> = world.player.upgrades.upgrades.iter().map(|u| u.class_id).collect();
        assert_eq!(classes, [7, 32, 70], "in the order of the classes");
        assert_eq!(level(&three, 0, 32, 9), Ok(Some(4)), "kept");
        assert_eq!(level(&three, 0, 32, 1), Ok(Some(1)), "the other stats at 1");
        let back = set(&three, 32, 9, 5);
        assert_eq!(back.len(), three.len(), "changed in place");
        assert_eq!(set(&back, 32, 9, 4), three, "and back");
        let mut small = vec![0u8; chunk.len()];
        assert!(set_level(&chunk, (0, 1, 1), 2, &mut small).is_err(), "no room");
    }
}
