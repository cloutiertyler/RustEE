//! Writing play's state back into a players chunk, for a saved game in the original's format
//! (`notes/saved-games-format.md` 5).
//!
//! The original writes every player and unit afresh (`EEPlayer::Save` 0055aaa8, `RTSUnit::Save`
//! 00628e8e, `EEUnit::Save` 00616ebf, `EEComplexUnit::Save` 005e6c29), the same fields its
//! loaders read. The port knows only part of what those fields mean, so it writes over a chunk
//! that already holds the game's players and units (the scenario or saved game the world was
//! loaded from): the fields the reader reports are set from the world, everything else is
//! kept as the file had it. A unit that died becomes an entry with no unit; a unit play made gets
//! the entry its class has when made ([`crate::fresh::add_units_as`]).

use crate::players::{
    self, DIPLOMACY_SLOTS, EPOCH_SLOTS, OFF_MAP, STOCKPILE_SLOTS, TILE_MAX, Unit, put_word,
};
use crate::players_fields::{Player, PlayerBody, Unit as Entry};
use crate::{Error, index};

/// Where a unit stands and how whole it is, as a players chunk keeps it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// The tile `RTSUnit::Save` writes (`+0x1c`, `+0x20`): the footprint's lowest tile for a
    /// complex unit, [`OFF_MAP`] on both axes for a unit off the map.
    pub tile: (i32, i32),
    /// Hit points over the class's maximum, as `EEUnit::Save` writes them: above 1 for a unit
    /// that has more.
    pub hit_points: f32,
    /// For a complex unit, the translation of its transformation, in tiles: where it stands.
    pub translation: Option<(f32, f32)>,
    /// The `EEUnit` resource fields `EEUnit::Save` writes (`+0x38` type, `+0x40` amount): a
    /// resource's amount left or a gatherer's load; `None` keeps the file's.
    pub resource: Option<(u32, i32)>,
    /// For a complex unit, whether its construction is finished (`+0x340`, step 6 of
    /// `EEComplexUnit::Save`): clear for a building site still being built; `None` keeps the
    /// file's.
    pub finished: Option<bool>,
}

/// What [`rewrite_units`] does with one unit entry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rewrite {
    /// Left as the chunk has it.
    Keep,
    /// Placed and healed as given; every other field kept.
    Update(Placement),
    /// Turned into an entry with no unit (its class id and a zero byte), as a dead unit leaves
    /// no unit behind; every count stays as it was.
    Remove,
}

/// What [`rewrite_units`] wrote.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rewritten {
    pub length: u32,
    pub updated: u32,
    pub removed: u32,
}

/// Copies an unpacked players chunk into `out`, each present unit entry as `rewrite` says, and
/// returns the new chunk's length. Nothing is written when the chunk does not read or a
/// placement is out of range (a tile off the grid but not [`OFF_MAP`], a share of hit points
/// below 0 or not finite, a translation for a plain unit or one not finite).
pub fn rewrite_units(
    chunk: &[u8],
    out: &mut [u8],
    rewrite: &mut dyn FnMut(&Unit) -> Rewrite,
) -> Result<Rewritten, Error> {
    let before = players::read(chunk, &mut |_| {}, &mut |_| {})?;
    let mut writer = Copier { source: chunk, out, read: 0, written: 0 };
    let mut done = Rewritten::default();
    let mut failed = None;
    players::read(chunk, &mut |_| {}, &mut |unit| {
        if failed.is_none() {
            let wanted = rewrite(&unit);
            failed = writer.entry(&unit, wanted).err();
            done.updated += u32::from(matches!(wanted, Rewrite::Update(_)));
            done.removed += u32::from(wanted == Rewrite::Remove);
        }
    })?;
    if let Some(error) = failed {
        return Err(error);
    }
    writer.copy_to(chunk.len())?;
    assert_eq!(writer.read, chunk.len(), "the whole chunk copied");
    assert!(writer.written <= chunk.len(), "an emptied entry is shorter, a kept one the same");
    done.length = u32::try_from(writer.written).map_err(|_| Error::TooLarge)?;
    let after = players::read(&writer.out[..writer.written], &mut |_| {}, &mut |_| {})?;
    assert_eq!(after.absent_units, before.absent_units + done.removed, "a removed entry each");
    assert_eq!(after.players, before.players, "every player kept");
    assert!(done.updated + done.removed <= before.simple_units + before.complex_units);
    Ok(done)
}

/// Takes the entry [`rewrite_records`] writes in place of the one it read.
pub type Emit<'e> = dyn FnMut(&Entry<'_>) -> Result<(), Error> + 'e;

/// Copies an unpacked players chunk into `out`, handing each present unit's entry to `edit`
/// with the number of its player's record, which writes the entry that takes its place, or none
/// to keep it; returns the new chunk's length. An entry may grow or shrink (a path, a goal
/// queue): the chunk holds no offsets.
pub fn rewrite_records(
    chunk: &[u8],
    out: &mut [u8],
    edit: &mut dyn FnMut(&Entry<'_>, &mut Emit<'_>) -> Result<(), Error>,
) -> Result<u32, Error> {
    let before = players::read(chunk, &mut |_| {}, &mut |_| {})?;
    let mut writer = Copier { source: chunk, out, read: 0, written: 0 };
    let mut failed = None;
    players::read(chunk, &mut |_| {}, &mut |unit| {
        if failed.is_none() {
            failed = writer.record(&unit, edit).err();
        }
    })?;
    if let Some(error) = failed {
        return Err(error);
    }
    writer.copy_to(chunk.len())?;
    let length = writer.written;
    let after = players::read(&writer.out[..length], &mut |_| {}, &mut |_| {})?;
    assert_eq!(after.players, before.players, "every player kept");
    assert_eq!(after.complex_units, before.complex_units, "every unit kept");
    u32::try_from(length).map_err(|_| Error::TooLarge)
}

/// Takes the record [`rewrite_players`] writes in place of the one it read.
pub type EmitPlayer<'e> = dyn FnMut(&PlayerBody<'_>) -> Result<(), Error> + 'e;

/// Edits a player's record: its place in the chunk, the record, and where the one that takes
/// its place goes.
pub type EditPlayer<'e> =
    dyn FnMut(u32, &PlayerBody<'_>, &mut EmitPlayer<'_>) -> Result<(), Error> + 'e;

/// Copies an unpacked players chunk into `out`, handing each player's record to `edit`, which
/// writes the one that takes its place, or none to keep it; returns the new chunk's length. A
/// record may grow or shrink: the chunk holds no offsets.
pub fn rewrite_players(
    chunk: &[u8],
    out: &mut [u8],
    edit: &mut EditPlayer<'_>,
) -> Result<u32, Error> {
    let read = crate::players_fields::read(chunk)?;
    // The count, the players in use and the local player come first.
    out.get_mut(..HEAD_BYTES).ok_or(Error::OutputSmall)?.copy_from_slice(&chunk[..HEAD_BYTES]);
    let mut written = HEAD_BYTES;
    for (slot, player) in (0u32..).zip(read.players.iter()) {
        let room = &mut out[written..];
        let mut length = None;
        edit(slot, &player.player, &mut |body| {
            let (kind, computer) = (player.kind, player.computer);
            let made = Player { kind, player: *body, computer };
            length = Some(crate::persist::write(&made, room)?);
            Ok(())
        })?;
        let length = match length {
            Some(length) => length,
            None => crate::persist::write(&player, &mut out[written..])?,
        };
        written += index(length);
    }
    let after = crate::players_fields::read(&out[..written])?;
    assert_eq!(after.players.count(), read.players.count(), "every player kept");
    assert!(written <= out.len(), "inside the output");
    u32::try_from(written).map_err(|_| Error::TooLarge)
}

/// The chunk's words before its first player.
const HEAD_BYTES: usize = 12;

/// Copies a chunk into an output, entry by entry.
struct Copier<'a, 'b> {
    source: &'a [u8],
    out: &'b mut [u8],
    /// How far the source has been copied, and how far the output has been written.
    read: usize,
    written: usize,
}

impl Copier<'_, '_> {
    /// Writes what `edit` makes of one unit's entry, or the entry as it was.
    fn record(
        &mut self,
        unit: &Unit,
        edit: &mut dyn FnMut(&Entry<'_>, &mut Emit<'_>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let (start, end) = (index(unit.record.0), index(unit.record.1));
        self.copy_to(start)?;
        let entry = crate::persist::read_whole::<Entry<'_>>(&self.source[start..end])?;
        assert_eq!(entry.rts.unit_id, unit.unit_id, "the entry of the unit read");
        let mut length = None;
        let room = &mut self.out[self.written..];
        edit(&entry, &mut |made| {
            length = Some(index(crate::persist::write(made, room)?));
            Ok(())
        })?;
        match length {
            Some(length) => (self.read, self.written) = (end, self.written + length),
            None => self.copy_to(end)?,
        }
        assert_eq!(self.read, end, "past the entry");
        assert!(self.written <= self.out.len(), "inside the output");
        Ok(())
    }

    /// Copies the source up to `end`.
    fn copy_to(&mut self, end: usize) -> Result<(), Error> {
        assert!(end >= self.read && end <= self.source.len(), "forward, inside the source");
        let length = end - self.read;
        let target = self.out.get_mut(self.written..self.written + length);
        target.ok_or(Error::OutputSmall)?.copy_from_slice(&self.source[self.read..end]);
        self.read = end;
        self.written += length;
        assert!(self.written <= self.out.len(), "inside the output");
        assert_eq!(self.read, end, "copied up to where asked");
        Ok(())
    }

    /// Writes one unit's entry as `wanted` says.
    fn entry(&mut self, unit: &Unit, wanted: Rewrite) -> Result<(), Error> {
        let (start, end) = (index(unit.record.0), index(unit.record.1));
        self.copy_to(start)?;
        let at = self.written;
        if wanted == Rewrite::Remove {
            let target = self.out.get_mut(at..at + 5).ok_or(Error::OutputSmall)?;
            target[..4].copy_from_slice(&unit.class_id.to_le_bytes());
            target[4] = 0;
            self.read = end;
            self.written += 5;
            assert!(end - start > 5, "a present entry is longer than an empty one");
            return Ok(());
        }
        self.copy_to(end)?;
        if let Rewrite::Update(placement) = wanted {
            check(unit, &placement)?;
            place(&mut self.out[at..self.written], unit, &placement);
        }
        assert_eq!(self.read, end, "the whole entry");
        assert_eq!(self.written - at, end - start, "kept or updated, an entry keeps its size");
        Ok(())
    }
}

/// Whether a placement can be written for `unit`.
fn check(unit: &Unit, placement: &Placement) -> Result<(), Error> {
    let (x, y) = placement.tile;
    let off = x == OFF_MAP && y == OFF_MAP;
    let on = (0..=TILE_MAX).contains(&x) && (0..=TILE_MAX).contains(&y);
    let share = placement.hit_points;
    let translation_fits = match placement.translation {
        None => true,
        Some((tx, ty)) => unit.complex && tx.is_finite() && ty.is_finite(),
    };
    if placement.finished.is_some() && !unit.complex {
        return Err(Error::Malformed);
    }
    if !(off || on) || !(share >= 0.0 && share.is_finite()) || !translation_fits {
        return Err(Error::Malformed);
    }
    assert!(off != on, "on the grid or off the map, not both");
    assert!(share.is_finite(), "a share in range is finite");
    assert!(placement.translation.is_none() || unit.complex, "only complex units translate");
    Ok(())
}

/// Writes a checked placement into a copy of `unit`'s entry.
fn place(entry: &mut [u8], unit: &Unit, placement: &Placement) {
    let tile = unit.tile_at - unit.record.0;
    let (x, y) = placement.tile;
    put_word(entry, tile, u32::from_le_bytes(x.to_le_bytes()));
    put_word(entry, tile + 4, u32::from_le_bytes(y.to_le_bytes()));
    // After the tile and the id, three flag bytes, then `EEUnit::Save`'s resource type, the
    // hit-point share and the resource amount.
    put_word(entry, tile + 12 + 3 + 4, placement.hit_points.to_bits());
    if let Some((kind, amount)) = placement.resource {
        put_word(entry, tile + 12 + 3, kind);
        put_word(entry, tile + 12 + 3 + 8, u32::from_le_bytes(amount.to_le_bytes()));
    }
    if let (Some(finished), Some(at)) = (placement.finished, unit.finished_at) {
        entry[index(at - unit.record.0)] = u8::from(finished);
    }
    if let (Some((tx, ty)), Some(position_at)) = (placement.translation, unit.position_at) {
        // The transformation follows the 12 position bytes; x and y translate at 3 and 7.
        let translation = position_at - unit.record.0 + 12;
        put_word(entry, translation + 3 * 4, tx.to_bits());
        put_word(entry, translation + 7 * 4, ty.to_bits());
    }
    let id_at = index(tile + 8);
    assert_eq!(entry[id_at..id_at + 4], unit.unit_id.to_le_bytes(), "the same unit");
    assert!(placement.translation.is_none() || unit.complex, "checked");
}

/// One player's state as play left it, for [`update_player`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerState {
    pub stockpile: [i32; STOCKPILE_SLOTS as usize],
    /// The stance toward each slot (0 self or allied, 1 hostile); `None` keeps the file's.
    pub stances: [Option<u32>; DIPLOMACY_SLOTS as usize],
    /// The tech tree's current and starting epochs; ignored for a player with no tree.
    pub epochs: Option<(u32, u32)>,
    /// The serial the next unit gets, at least; the file's is kept when it is larger.
    pub next_serial: u32,
    /// The player's tally (`EEPlayer+0xb0c`, step 7's word before the stockpile's count).
    pub tally: u32,
}

/// Writes player `player`'s state into an unpacked players chunk, in place: its tally,
/// stockpile, stances, epochs and serial counter, and the researched flag of each tech (by id) that
/// `researched` answers for (`None` keeps the file's flag). Every field is fixed in size, so
/// nothing moves. Returns whether the chunk has that player.
pub fn update_player(
    chunk: &mut [u8],
    player: u32,
    state: &PlayerState,
    researched: &dyn Fn(i32) -> Option<bool>,
) -> Result<bool, Error> {
    if state.stances.iter().flatten().any(|s| *s > 1)
        || state.epochs.is_some_and(|(e, s)| e >= EPOCH_SLOTS || s >= EPOCH_SLOTS)
    {
        return Err(Error::Malformed);
    }
    let Some(found) = players::find_player(chunk, player)? else { return Ok(false) };
    let (stockpile_at, diplomacy_at, epoch_at) =
        (found.stockpile_at, found.diplomacy_at, found.epoch_at);
    let (serial_at, serial) = (found.serial_at, found.next_serial.max(state.next_serial));
    let (techs_at, techs) = (found.techs_at, found.tech_states().count());
    // The tally, then the stockpile's count (always seven), then the seven words.
    let tally_at = stockpile_at - 8;
    put_word(chunk, tally_at, state.tally);
    for (slot, amount) in (0u32..).zip(state.stockpile) {
        put_word(chunk, stockpile_at + 4 * slot, u32::from_le_bytes(amount.to_le_bytes()));
    }
    for (slot, stance) in (0u32..).zip(state.stances) {
        if let Some(stance) = stance {
            put_word(chunk, diplomacy_at + 5 * slot, stance);
        }
    }
    if let (Some(at), Some((epoch, starting))) = (epoch_at, state.epochs) {
        put_word(chunk, at, epoch);
        put_word(chunk, at + 4, starting);
    }
    put_word(chunk, serial_at, serial & 0x00ff_ffff);
    set_researched(chunk, techs_at, techs, researched);
    let again = players::find_player(chunk, player)?.expect("still there");
    assert_eq!(again.stockpile, state.stockpile, "the stockpile reads back");
    assert_eq!(again.stockpile_at, stockpile_at, "nothing moved");
    let count_at = index(stockpile_at - 4);
    assert_eq!(chunk[count_at..count_at + 4], STOCKPILE_SLOTS.to_le_bytes(), "the count");
    assert_eq!(again.next_serial, serial & 0x00ff_ffff, "the counter reads back");
    let mut set = state.stances.iter().zip(again.diplomacy);
    assert!(set.all(|(s, d)| s.is_none_or(|s| s == d)), "each stance set reads back");
    assert!(
        state.epochs.is_none() || epoch_at.is_none() || again.epoch == state.epochs.map(|e| e.0)
    );
    Ok(true)
}

/// Sets the researched flag of each of the `techs` entries at `techs_at` that `researched`
/// has an answer for.
fn set_researched(
    chunk: &mut [u8],
    techs_at: u32,
    techs: usize,
    researched: &dyn Fn(i32) -> Option<bool>,
) {
    assert!(techs <= index(players::LIST_COUNT_MAX), "a bounded list");
    assert!(techs == 0 || index(techs_at) + techs * 7 <= chunk.len(), "inside the chunk");
    for entry in 0..techs {
        let at = index(techs_at) + entry * 7;
        let id = i32::from_le_bytes([chunk[at], chunk[at + 1], chunk[at + 2], chunk[at + 3]]);
        if let Some(flag) = researched(id) {
            chunk[at + 4] = u8::from(flag);
            assert_eq!(chunk[at + 4] != 0, flag, "the flag written");
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;

    fn words(bytes: &mut Vec<u8>, values: &[u32]) {
        values.iter().for_each(|value| bytes.extend_from_slice(&value.to_le_bytes()));
    }

    fn string(bytes: &mut Vec<u8>, text: &[u8]) {
        words(bytes, &[u32::try_from(text.len()).unwrap() + 1]);
        bytes.extend_from_slice(text);
        bytes.push(0);
    }

    /// A complex unit's entry as `EEComplexUnit::Restore` reads it: every list empty, no goal
    /// queues, the transformation the identity moved to `translation`.
    fn complex_unit(bytes: &mut Vec<u8>, (class, tile, id): (u32, (i32, i32), u32), at: [f32; 2]) {
        words(bytes, &[class]);
        bytes.extend_from_slice(&[1, 1]);
        let tile =
            [u32::from_le_bytes(tile.0.to_le_bytes()), u32::from_le_bytes(tile.1.to_le_bytes())];
        words(bytes, &[tile[0], tile[1], id]);
        bytes.extend_from_slice(&[0, 0, 1]);
        words(bytes, &[0, 1.0f32.to_bits(), 0, 0]);
        // 1-2: three id lists and the waypoints.
        words(bytes, &[0, 0, 0, 0]);
        // 3: the position (zeros), then the transformation.
        words(bytes, &[0, 0, 0]);
        let mut transform = [0.0f32; 16];
        (transform[0], transform[5], transform[10], transform[15]) = (1.0, 1.0, 1.0, 1.0);
        (transform[3], transform[7]) = (at[0], at[1]);
        transform.iter().for_each(|v| words(bytes, &[v.to_bits()]));
        bytes.extend_from_slice(&[0; 1 + 4 + 4 + 12 + 12 + 8 + 4 + 4 + 16 + 4]);
        // 4: no floats; 5-8: fixed fields; 9: no goal queues; 10-13.
        words(bytes, &[0]);
        // Step 6's 14th byte is the construction byte (`+0x340`): built.
        let mut fixed = [0u8; 120 + 31 + 21 + 35];
        fixed[120 + 13] = 1;
        bytes.extend_from_slice(&fixed);
        words(bytes, &[0]);
        bytes.extend_from_slice(&[0; 16]);
        words(bytes, &[0]);
        bytes.extend_from_slice(&[0; 31 + 44]);
        words(bytes, &[0]);
        bytes.extend_from_slice(&[0; 24]);
    }

    /// One player, number 1, with the given unit entries in bucket 0 and a tech tree of two
    /// techs (ids 40 and 41, the first researched), then every list empty.
    fn chunk(units: (u32, &[u8])) -> Vec<u8> {
        let mut bytes = Vec::new();
        words(&mut bytes, &[2, 2, 1]);
        let mut world = Vec::new();
        player(&mut world, 0, (0, &[]));
        bytes.extend_from_slice(&world);
        player(&mut bytes, 1, units);
        bytes
    }

    fn player(bytes: &mut Vec<u8>, number: u32, units: (u32, &[u8])) {
        words(bytes, &[0]);
        words(bytes, &[0; 10]);
        words(bytes, &[0, 16]);
        bytes.extend_from_slice(&[0, 0]);
        words(bytes, &[9, number, 0, 0, 0]);
        string(bytes, b"Player");
        words(bytes, &[units.0, units.0]);
        bytes.extend_from_slice(units.1);
        words(bytes, &[0; 127]);
        bytes.push(0);
        words(bytes, &[0]);
        // A tech tree: 14 epochs, a word, two techs, epochs 3, 2, 13, a word per epoch.
        bytes.push(1);
        words(bytes, &[14, 0, 2, 40]);
        bytes.extend_from_slice(&[1, 0, 0]);
        words(bytes, &[41]);
        bytes.extend_from_slice(&[0, 0, 0]);
        words(bytes, &[3, 2, 13]);
        words(bytes, &[0; 14]);
        words(bytes, &[0, 7, 0, 0, 10, 20, 30, 40, 50, 0]);
        string(bytes, b"Human");
        words(bytes, &[0, 0, 0, 0]);
        for slot in 0..DIPLOMACY_SLOTS {
            words(bytes, &[u32::from(slot != number && slot != 0)]);
            bytes.push(0);
        }
        words(bytes, &[0, 0, 0, 0, 0, 0]);
        bytes.push(0);
        words(bytes, &[0, 0, 0, 0]);
        bytes.extend_from_slice(&[0, 0]);
        string(bytes, b"");
        words(bytes, &[0; 40]);
        string(bytes, b"");
        words(bytes, &[0; 12]);
    }

    fn units_of(chunk: &[u8]) -> Vec<Unit> {
        let mut units = Vec::new();
        players::read(chunk, &mut |_| {}, &mut |u| units.push(u)).unwrap();
        units
    }

    /// Three complex units: one moved, hurt and unbuilt, one killed, one kept. The moved one
    /// reads back with its tile, share, translation and construction byte cleared, the killed one is gone with its entry counted as
    /// empty, the kept one is byte for byte as it was, and the chunk ends where it should.
    #[test]
    fn units_are_moved_healed_and_removed() {
        let mut entries = Vec::new();
        complex_unit(&mut entries, (7, (3, 4), 1 << 24 | 1), [3.5, 4.5]);
        complex_unit(&mut entries, (7, (5, 5), 1 << 24 | 2), [5.5, 5.5]);
        complex_unit(&mut entries, (8, (6, 6), 1 << 24 | 3), [7.0, 7.0]);
        let bytes = chunk((3, &entries));
        let mut out = std::vec![0u8; bytes.len()];
        let moved = Placement {
            tile: (9, 2),
            hit_points: 0.25,
            translation: Some((9.75, 2.5)),
            resource: None,
            finished: Some(false),
        };
        assert_eq!(units_of(&bytes)[0].finished, Some(true), "built before");
        let done = rewrite_units(&bytes, &mut out, &mut |u| match u.unit_id & 0xff {
            1 => Rewrite::Update(moved),
            2 => Rewrite::Remove,
            _ => Rewrite::Keep,
        })
        .unwrap();
        assert_eq!((done.updated, done.removed), (1, 1));
        let units = units_of(&out[..done.length as usize]);
        assert_eq!(units.len(), 2);
        let first = units[0];
        assert_eq!((first.tile_x, first.tile_y, first.hit_points), (9, 2, 0.25));
        assert_eq!(first.transform.map(|t| (t[3], t[7])), Some((9.75, 2.5)));
        assert_eq!(first.finished, Some(false), "a site still being built");
        let kept = units[1];
        let (start, end) = (kept.record.0 as usize, kept.record.1 as usize);
        let original = units_of(&bytes)[2];
        assert_eq!(
            &out[start..end],
            &bytes[original.record.0 as usize..original.record.1 as usize]
        );
    }

    /// A tile off the grid, a share above one and a translation for a plain unit are refused,
    /// and so is an output too short for the chunk.
    #[test]
    fn bad_placements_are_refused() {
        let mut entries = Vec::new();
        complex_unit(&mut entries, (7, (3, 4), 1 << 24 | 1), [3.5, 4.5]);
        let bytes = chunk((1, &entries));
        let mut out = std::vec![0u8; bytes.len()];
        for placement in [
            Placement {
                tile: (-1, 4),
                hit_points: 1.0,
                translation: None,
                resource: None,
                finished: None,
            },
            Placement {
                tile: (3, 4),
                hit_points: -0.5,
                translation: None,
                resource: None,
                finished: None,
            },
            Placement {
                tile: (3, 4),
                hit_points: 1.0,
                translation: Some((f32::NAN, 1.0)),
                resource: None,
                finished: None,
            },
        ] {
            let result = rewrite_units(&bytes, &mut out, &mut |_| Rewrite::Update(placement));
            assert_eq!(result, Err(Error::Malformed));
        }
        let mut short = std::vec![0u8; bytes.len() - 1];
        let result = rewrite_units(&bytes, &mut short, &mut |_| Rewrite::Keep);
        assert_eq!(result, Err(Error::OutputSmall));
        let held = Placement {
            tile: (OFF_MAP, OFF_MAP),
            hit_points: 0.5,
            translation: None,
            resource: None,
            finished: None,
        };
        let done = rewrite_units(&bytes, &mut out, &mut |_| Rewrite::Update(held)).unwrap();
        assert_eq!(units_of(&out[..done.length as usize])[0].tile_x, OFF_MAP, "held");
    }

    /// A player's stockpile, stances, epochs, serial and researched flags are written where the
    /// reader finds them; techs the state has no answer for keep their flags.
    #[test]
    fn a_player_is_updated_in_place() {
        let mut bytes = chunk((0, &[]));
        let length = bytes.len();
        let mut stances = [None; DIPLOMACY_SLOTS as usize];
        stances[2] = Some(0);
        let researched = |id: i32| (id == 41).then_some(true);
        let state = PlayerState {
            stockpile: [0, 0, 1, 2, 3, 4, 5],
            stances,
            epochs: Some((5, 2)),
            next_serial: 40,
            tally: 150,
        };
        assert_eq!(update_player(&mut bytes, 1, &state, &researched), Ok(true));
        let missing = update_player(&mut bytes, 5, &state, &researched);
        assert_eq!(missing, Ok(false), "no such player");
        assert_eq!(bytes.len(), length, "nothing moved");
        let mut found = Vec::new();
        players::read(&bytes, &mut |p| found.push(p), &mut |_| {}).unwrap();
        let player = found[1];
        assert_eq!(player.stockpile, [0, 0, 1, 2, 3, 4, 5]);
        assert_eq!((player.diplomacy[2], player.diplomacy[3]), (0, 1), "one stance set");
        assert_eq!(
            (player.epoch, player.starting_epoch, player.next_serial),
            (Some(5), Some(2), 40)
        );
        let flags: Vec<bool> = player.tech_states().map(|t| t.researched).collect();
        assert_eq!(flags, [true, true]);
        let fields = crate::players_fields::read(&bytes).unwrap();
        let tallies: Vec<u32> = fields.players.iter().map(|p| p.player.word_b0c).collect();
        assert_eq!(tallies[1], 150, "the tally before the stockpile");
        let bad = PlayerState { epochs: Some((14, 0)), ..state };
        assert_eq!(update_player(&mut bytes, 1, &bad, &researched), Err(Error::Malformed));
    }

    /// A unit added with a given id gets that id, and the owner's counter moves past it; an id
    /// whose top byte is another player's is refused.
    #[test]
    fn units_are_added_with_their_ids() {
        let mut entries = Vec::new();
        complex_unit(&mut entries, (7, (3, 4), 1 << 24 | 1), [3.5, 4.5]);
        let bytes = chunk((1, &entries));
        let mut out = std::vec![0u8; bytes.len() * 2];
        let added = players::add_unit_with_id(&bytes, 7, (0, 0), 1 << 24 | 30, &mut out);
        let added = added.unwrap().unwrap();
        assert_eq!(added.unit_id, 1 << 24 | 30);
        let grown = &out[..added.length as usize];
        assert!(units_of(grown).iter().any(|u| u.unit_id == 1 << 24 | 30));
        let mut serials = Vec::new();
        players::read(grown, &mut |p| serials.push(p.next_serial), &mut |_| {}).unwrap();
        assert_eq!(serials[1], 31, "past the new serial");
        let mut again = std::vec![0u8; grown.len() * 2];
        let wrong = players::add_unit_with_id(grown, 7, (0, 0), 2 << 24 | 30, &mut again);
        assert_eq!(wrong, Ok(None), "no player numbered 2");
        let taken = players::add_unit_with_id(grown, 7, (0, 0), 1 << 24 | 30, &mut again);
        assert_eq!(taken, Err(Error::Malformed), "the id is taken");
    }
}
