//! The scenario editor's deletions, applied to an unpacked players chunk: the units tab's
//! Delete (`EESEADeleteUnit::Execute` 00596990 and `DeleteComplexUnit` 00596913) and the
//! terrain tab's Bulldozer (`EESEAPaintMoutains::Execute` 005984e0), which deletes every unit
//! standing on the brushed tiles (`notes/scenario-editor.md` 2).
//!
//! The original kills each unit and queues it for deletion; what reaches the saved file is the
//! unit gone, its occupants gone with it (`EEComplexUnit::KillOccupants` 005eb000, called until
//! the occupant list is empty), and, for a unit that was itself an occupant, its id taken out of
//! its holder's occupant list (`FUN_00596b48` unloads it, `EEComplexUnit::UnloadOccupant`
//! 005eed30). A deleted unit's entry becomes an empty entry, as
//! [`crate::players::remove_unit`] writes it, so no count in the chunk changes; an occupant list
//! that loses ids is shortened, its count with it (nothing in the chunk records sizes).

use crate::players::{self, Links, Unit};
use crate::{Error, index};

/// The most units one deletion names; the editor's selection and a brush's rectangle are far
/// smaller.
pub const DELETE_MAX: u32 = 1024;

/// Copies the chunk into the output as the edits come, in the chunk's order: each edit
/// replaces `start..end` with its bytes. Deletions only shrink the chunk, so an output as long
/// as it always holds the result.
struct Writer<'a> {
    chunk: &'a [u8],
    out: &'a mut [u8],
    /// The chunk's bytes copied or replaced so far, and the output's bytes written.
    from: usize,
    to: usize,
}

impl Writer<'_> {
    /// Replaces `start..end` with `with`; an edit before the last one's end is malformed.
    fn edit(&mut self, (start, end): (u32, u32), with: &[u8]) -> Result<(), Error> {
        let (start, end) = (index(start), index(end));
        if start < self.from || end < start || end > self.chunk.len() {
            return Err(Error::Malformed);
        }
        if with.len() > end - start {
            return Err(Error::TooLarge);
        }
        let kept = start - self.from;
        self.out[self.to..self.to + kept].copy_from_slice(&self.chunk[self.from..start]);
        self.to += kept;
        self.out[self.to..self.to + with.len()].copy_from_slice(with);
        self.to += with.len();
        self.from = end;
        assert!(self.to <= self.from, "the output never runs ahead of the chunk");
        assert!(self.from <= self.chunk.len(), "inside the chunk");
        Ok(())
    }

    /// Copies the rest; the output's length.
    fn finish(mut self) -> usize {
        let rest = self.chunk.len() - self.from;
        self.out[self.to..self.to + rest].copy_from_slice(&self.chunk[self.from..]);
        self.to += rest;
        assert!(self.to <= self.chunk.len(), "deletions shrink");
        assert!(self.to <= self.out.len(), "inside the output");
        self.to
    }
}

/// Deletes the units `ids` names from an unpacked players chunk, written into `out`, as the
/// editor's Delete does: each unit, every occupant of each, and each one's id from the
/// occupant list of a holder that stays. Calls `removed` with the id of every unit deleted, in
/// the chunk's order. Returns the new chunk's length; ids no unit has are passed over. `out`
/// must be as long as `chunk`.
pub fn delete_units(
    chunk: &[u8],
    ids: &[u32],
    out: &mut [u8],
    removed: &mut dyn FnMut(u32),
) -> Result<u32, Error> {
    if ids.len() > index(DELETE_MAX) {
        return Err(Error::TooLarge);
    }
    if out.len() < chunk.len() {
        return Err(Error::OutputSmall);
    }
    let named = |id: u32| Links::names(id) && ids.contains(&id);
    let mut writer = Writer { chunk, out, from: 0, to: 0 };
    let (mut failed, mut deleted) = (None, 0u32);
    // `read` reports units in the chunk's order, and each unit's edits lie inside its entry.
    players::read(chunk, &mut |_| {}, &mut |unit| {
        // A unit's id may be 0 (the world's first), and a holder's too.
        let result = if ids.contains(&unit.unit_id) || named(unit.links.holder) {
            deleted += 1;
            removed(unit.unit_id);
            let mut empty = [0u8; 5];
            empty[..4].copy_from_slice(&unit.class_id.to_le_bytes());
            writer.edit(unit.record, &empty)
        } else {
            unload(chunk, &unit, ids, &mut writer)
        };
        failed = failed.or(result.err());
    })?;
    if let Some(error) = failed {
        return Err(error);
    }
    let length = writer.finish();
    assert!(deleted == 0 || length < chunk.len(), "a deletion shrinks the chunk");
    assert!(deleted > 0 || length <= chunk.len(), "never grows");
    u32::try_from(length).map_err(|_| Error::TooLarge)
}

/// Takes the deleted ids out of surviving `holder`'s occupant list (`FUN_00596b48` for each
/// deleted occupant): the shorter count, then the list without them.
fn unload(chunk: &[u8], holder: &Unit, ids: &[u32], writer: &mut Writer<'_>) -> Result<(), Error> {
    let links = holder.links;
    let word = |slot: u32| -> Result<u32, Error> {
        let at = index(links.occupants_at + slot * 4);
        let bytes = chunk.get(at..at + 4).ok_or(Error::Malformed)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    };
    let mut kept = links.occupant_count;
    for slot in 0..links.occupant_count {
        kept -= u32::from(ids.contains(&word(slot)?));
    }
    if kept == links.occupant_count {
        return Ok(());
    }
    assert!(links.occupants_at >= 4, "a count before the ids");
    writer.edit((links.occupants_at - 4, links.occupants_at), &kept.to_le_bytes())?;
    for slot in 0..links.occupant_count {
        if ids.contains(&word(slot)?) {
            let at = links.occupants_at + slot * 4;
            writer.edit((at, at + 4), &[])?;
        }
    }
    assert!(kept < links.occupant_count, "the list shrank");
    Ok(())
}

/// The longest chain followed: a gate's five parts (`+0x1cc` and `+0x1d0`), an airport's four
/// pieces.
pub const CHAIN_MAX: u32 = 8;
const _: () = assert!(CHAIN_MAX >= 5, "a gate's chain fits");

/// The outermost unit of unit `id`'s chain, following each unit's container (`+0x1cc`) up as
/// the Bulldozer does before it deletes (`EESEAPaintMoutains::Execute` 005984e0): for a gate's
/// part, its middle part. `links` gives a unit's container and next ids (-1 for none),
/// `None` for an id the chunk lacks. A chain climbing past [`CHAIN_MAX`] links, which no unit
/// the game makes has (a loop in a damaged file among them), is refused (`Error::Malformed`):
/// the original's loop has no bound.
pub fn outermost(id: u32, links: &dyn Fn(u32) -> Option<(u32, u32)>) -> Result<u32, Error> {
    let mut at = id;
    for step in 0..=CHAIN_MAX {
        match links(at) {
            Some((container, _)) if Links::names(container) && container != at => {
                if step == CHAIN_MAX {
                    return Err(Error::Malformed);
                }
                at = container;
            }
            _ => break,
        }
    }
    assert!(at == id || Links::names(at), "a unit");
    assert!(at == id || links(id).is_some(), "a chain climbs from a unit of the chunk");
    Ok(at)
}

/// Calls `found` with `id` and with every unit chained after it (`+0x1d0`), in order, as
/// Delete deletes a complex unit and then the one chained to it (`DeleteComplexUnit` 00596913):
/// for a gate's middle part, all five. Returns how many. A chain longer than [`CHAIN_MAX`]
/// links after the unit is refused before `found` hears any (`Error::Malformed`).
pub fn chained_after(
    id: u32,
    links: &dyn Fn(u32) -> Option<(u32, u32)>,
    found: &mut dyn FnMut(u32),
) -> Result<u32, Error> {
    let mut parts = [0u32; CHAIN_MAX as usize + 1];
    parts[0] = id;
    let (mut at, mut count) = (id, 1usize);
    for step in 0..=CHAIN_MAX {
        match links(at) {
            Some((_, next)) if Links::names(next) && next != id => {
                if step == CHAIN_MAX {
                    return Err(Error::Malformed);
                }
                parts[count] = next;
                (at, count) = (next, count + 1);
            }
            _ => break,
        }
    }
    for part in &parts[..count] {
        found(*part);
    }
    assert!(count >= 1, "the unit itself");
    assert!(count <= CHAIN_MAX as usize + 1, "a bounded chain");
    Ok(u32::try_from(count).expect("bounded"))
}

/// Calls `found` with the id of every unit standing on a tile of the rectangle from
/// `(left, bottom)` to `(right, top)`, both corners included, in the chunk's order: the units
/// the Bulldozer deletes (`EESEAPaintMoutains::Execute` walks the rectangle's tiles, top row
/// first, and takes every unit on each). A unit stands on the tile its position is on, which
/// the chunk records; units held by others are off the map. Returns how many.
pub fn units_on_tiles(
    chunk: &[u8],
    (left, bottom, right, top): (i32, i32, i32, i32),
    found: &mut dyn FnMut(u32),
) -> Result<u32, Error> {
    let mut count = 0u32;
    players::read(chunk, &mut |_| {}, &mut |unit| {
        let inside = (left..=right).contains(&unit.tile_x) && (bottom..=top).contains(&unit.tile_y);
        if inside && unit.tile_x != players::OFF_MAP {
            found(unit.unit_id);
            count += 1;
        }
    })?;
    assert!(count <= players::UNIT_COUNT_MAX * players::PLAYER_COUNT_MAX, "bounded");
    assert!(left > right || bottom > top || count < u32::MAX, "a count");
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chain longer than `CHAIN_MAX` links, or a loop, is refused, up its containers and down
    /// its next units alike, and `found` hears nothing of it; one of exactly `CHAIN_MAX` links
    /// is followed whole.
    #[test]
    fn a_chain_past_its_bound_is_refused() {
        // Unit `k` (1 to 20) is held by `k + 1` and followed by `k + 1`; `limit` ends the chain.
        let chain = |limit: u32| {
            move |id: u32| {
                (1..=limit).contains(&id).then(|| {
                    let next = if id < limit { id + 1 } else { u32::MAX };
                    (next, next)
                })
            }
        };
        let long = chain(20);
        assert_eq!(outermost(1, &long), Err(Error::Malformed), "past the bound upward");
        let mut heard = 0;
        assert_eq!(chained_after(1, &long, &mut |_| heard += 1), Err(Error::Malformed));
        assert_eq!(heard, 0, "nothing heard of a refused chain");
        let exact = chain(CHAIN_MAX + 1);
        assert_eq!(outermost(1, &exact), Ok(CHAIN_MAX + 1), "eight links up");
        assert_eq!(chained_after(1, &exact, &mut |_| {}), Ok(CHAIN_MAX + 1), "eight links down");
        let looped = |id: u32| (1..=2).contains(&id).then(|| (3 - id, 3 - id));
        assert_eq!(outermost(1, &looped), Err(Error::Malformed), "a loop climbs forever");
    }

    /// A campaign gate's links (container, next), the middle part heading the chain: the
    /// Bulldozer climbs from any part to the middle one, and Delete on the middle part takes all
    /// five in chain order, on a post only the post.
    #[test]
    fn chains_climb_to_the_middle_and_run_down_from_it() {
        let gate = [
            (0x190, (0x193, 0x194)),
            (0x191, (0x192, 0x193)),
            (0x192, (u32::MAX, 0x191)),
            (0x193, (0x191, 0x190)),
            (0x194, (0x190, u32::MAX)),
        ];
        let links = |id: u32| gate.iter().find(|(g, _)| *g == id).map(|(_, l)| *l);
        for (part, _) in gate {
            assert_eq!(outermost(part, &links), Ok(0x192), "part {part:#x}");
        }
        assert_eq!(outermost(0x999, &links), Ok(0x999), "a unit with no chain");
        let mut deleted = [0u32; 8];
        let mut count = 0;
        let parts = chained_after(0x192, &links, &mut |id| {
            deleted[count] = id;
            count += 1;
        });
        assert_eq!(parts, Ok(5), "the whole gate");
        assert_eq!(deleted[..count], [0x192, 0x191, 0x193, 0x190, 0x194]);
        assert_eq!(chained_after(0x194, &links, &mut |_| {}), Ok(1), "a post alone");
    }

    /// Edits apply in order: a range emptied to a class and a zero byte, a count rewritten, a
    /// word dropped; an edit behind the last one is refused.
    #[test]
    fn edits_apply_in_order() {
        let chunk = [1u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        let mut out = [0u8; 16];
        let mut writer = Writer { chunk: &chunk, out: &mut out, from: 0, to: 0 };
        writer.edit((0, 4), &[7, 0, 0, 0]).unwrap();
        writer.edit((4, 10), &[9, 0, 0, 0, 0]).unwrap();
        writer.edit((12, 16), &[]).unwrap();
        assert_eq!(writer.edit((2, 6), &[]), Err(Error::Malformed), "behind the last edit");
        let length = writer.finish();
        assert_eq!(&out[..length], &[7, 0, 0, 0, 9, 0, 0, 0, 0, 11, 12]);
    }
}
