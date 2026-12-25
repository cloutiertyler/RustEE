//! A unit put down elsewhere in an unpacked players chunk, as the scenario editor's move puts
//! one there (`EESEAMoveUnit::Execute` 00597472, `notes/scenario-editor.md` 3.7): its tile, a
//! complex unit's transformation, and the carrier that holds it when it went aboard one
//! (`EEComplexUnit::LoadOccupant_005e8715`; the carrier's own list is `crate::board`'s).

use crate::players::{self, put_word};
use crate::{Error, index};

/// Where the holder (`+0x1d8`) lies after a complex entry's position: the position and the
/// transformation (76 bytes), a flag and two words (9), two orientations and four words (40),
/// then the third word after the container (12).
const HOLDER_PAST_POSITION: u32 = 76 + 9 + 40 + 12;

/// Where a unit is put: its tile ([`players::OFF_MAP`] on both axes aboard a carrier), a complex
/// unit's transformation's first three rows, and the carrier holding it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub tile: (i32, i32),
    pub rows: [f32; 12],
    pub holder: Option<u32>,
}

/// Puts unit `unit_id` at `place`, in place; a simple unit, which has no transformation, takes
/// the tile alone. Returns whether a unit had that id; a simple unit has no holder, so one
/// asked to board is refused.
pub fn put_down(chunk: &mut [u8], unit_id: u32, place: &Place) -> Result<bool, Error> {
    if place.rows.iter().any(|v| !v.is_finite()) {
        return Err(Error::Malformed);
    }
    let mut found = None;
    players::read(chunk, &mut |_| {}, &mut |u| {
        if u.unit_id == unit_id && found.is_none() {
            found = Some(u);
        }
    })?;
    let Some(unit) = found else { return Ok(false) };
    if unit.position_at.is_none() && place.holder.is_some() {
        return Err(Error::Unsupported);
    }
    let words = [place.tile.0, place.tile.1].map(|v| u32::from_le_bytes(v.to_le_bytes()));
    put_word(chunk, unit.tile_at, words[0]);
    put_word(chunk, unit.tile_at + 4, words[1]);
    if let Some(position_at) = unit.position_at {
        for (slot, value) in (0u32..).zip(&place.rows) {
            put_word(chunk, position_at + 12 + slot * 4, value.to_bits());
        }
        let holder_at = position_at + HOLDER_PAST_POSITION;
        assert!(index(holder_at) + 4 <= chunk.len(), "the holder lies inside the entry");
        put_word(chunk, holder_at, place.holder.unwrap_or(u32::MAX));
    }
    let mut again = None;
    players::read(chunk, &mut |_| {}, &mut |u| {
        if u.unit_id == unit_id && again.is_none() {
            again = Some(u);
        }
    })?;
    let again = again.expect("the unit is still there");
    assert_eq!((again.tile_x, again.tile_y), place.tile, "the tile reads back");
    let held = again.links.holder == place.holder.unwrap_or(u32::MAX);
    assert!(!again.complex || held, "the holder reads back");
    Ok(true)
}
