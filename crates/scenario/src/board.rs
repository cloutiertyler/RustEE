//! A unit put aboard a carrier in an unpacked players chunk, as the scenario editor's placement
//! puts one there (`EESEAPlaceUnit::Execute` 005994ef calls
//! `EEComplexUnit::LoadOccupant_005e8715` on the carrier under the mouse,
//! `notes/scenario-editor.md` 3.5).
//!
//! `LoadOccupant` lowers the carrier's room (`+0x2a4`) by the passenger's population (class
//! `+0x558`), appends the passenger to the carrier's occupant list (`+0x6c`) and names the
//! carrier as the passenger's holder (`+0x1d8`). The passenger's own entry carries the holder
//! already (`crate::fresh::FreshComplex::holder`); this writes the carrier's two fields.

use crate::players::{self, put_word};
use crate::{Error, index};

/// The most occupants a list holds: a carrier's room is far smaller.
const OCCUPANTS_MAX: u32 = 1 << 16;

/// Writes complex unit `holder` of `chunk` into `out` with `passenger` aboard: its room lowered
/// by `population` and the passenger's id appended to its occupant list. Returns the new
/// chunk's length (four bytes longer), or `None` when no complex unit has the id `holder`, the
/// room is short (`LoadOccupant` refuses, returning 7), or the list already holds the passenger.
/// `out` must be at least four bytes longer than `chunk`.
pub fn board(
    chunk: &[u8],
    (holder, passenger): (u32, u32),
    population: u32,
    out: &mut [u8],
) -> Result<Option<u32>, Error> {
    if out.len() < chunk.len() + 4 {
        return Err(Error::OutputSmall);
    }
    let mut found = None;
    players::read(chunk, &mut |_| {}, &mut |u| {
        if u.unit_id == holder && u.complex && found.is_none() {
            found = Some(u.links);
        }
    })?;
    let Some(links) = found else { return Ok(None) };
    let word = |at: u32| -> Result<u32, Error> {
        let at = index(at);
        let bytes = chunk.get(at..at + 4).ok_or(Error::Malformed)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    };
    let room = i32::from_le_bytes(word(links.room_at)?.to_le_bytes());
    let short = i64::from(room) < i64::from(population);
    if links.occupant_count > OCCUPANTS_MAX {
        return Err(Error::Malformed);
    }
    let mut listed = false;
    for slot in 0..links.occupant_count {
        listed |= word(links.occupants_at + slot * 4)? == passenger;
    }
    if short || listed {
        return Ok(None);
    }
    let end = links.occupants_at + links.occupant_count * 4;
    if links.occupants_at < 4 || links.room_at < end {
        return Err(Error::Malformed);
    }
    let (end_index, length) = (index(end), chunk.len() + 4);
    out[..end_index].copy_from_slice(&chunk[..end_index]);
    out[end_index..end_index + 4].copy_from_slice(&passenger.to_le_bytes());
    out[end_index + 4..length].copy_from_slice(&chunk[end_index..]);
    put_word(out, links.occupants_at - 4, links.occupant_count + 1);
    let left = room - i32::try_from(population).map_err(|_| Error::Malformed)?;
    put_word(out, links.room_at + 4, u32::from_le_bytes(left.to_le_bytes()));
    assert!(left >= 0, "the room covered the passenger");
    assert!(length > chunk.len(), "the list grew by a word");
    Ok(Some(u32::try_from(length).map_err(|_| Error::TooLarge)?))
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::fresh::{Fresh, FreshComplex};
    use crate::players::{self, OFF_MAP};

    fn complex(transport_capacity: i32, holder: u32) -> Fresh {
        let mut transform = [0.0f32; 16];
        (transform[0], transform[5], transform[10], transform[15]) = (1.0, 1.0, 1.0, 1.0);
        let complex = FreshComplex {
            transform,
            scale: 1.0,
            animation: (7, 0, 0, false),
            turrets: 0,
            bob_phase: 0.0,
            speed_floor: 0.0,
            building: false,
            reload_milliseconds: 0,
            transport_capacity,
            heal_search_seconds: 0.0,
            ammunition: 0,
            stance: 0,
            garrison_ratio: 0.0,
            queues: 1,
            mana: (0.0, 0),
            cloaked: false,
            gate: false,
            behavior: 8,
            water_mode: 0,
            chain: (u32::MAX, u32::MAX),
            runway: 0,
            holder,
            action: crate::fresh::IDLE_ACTION,
        };
        Fresh { class_id: 2, resource: (0, 0), complex: Some(complex) }
    }

    /// A carrier with room 4 takes a passenger of population 3 placed off the map: the
    /// carrier's list holds it and its room is 1, the passenger names it as holder, and a
    /// second passenger of 3 is refused for want of room (`LoadOccupant_005e8715`).
    #[test]
    fn a_passenger_boards_and_the_room_falls() {
        use std::{vec, vec::Vec};
        let mut chunk = vec![0u8; 1 << 16];
        let length = crate::blank::players_chunk(2, &[], &mut chunk).unwrap() as usize;
        chunk.truncate(length);
        let add = |chunk: &Vec<u8>, fresh: &Fresh, tile: (i32, i32)| {
            let mut out = vec![0u8; chunk.len() + 1024];
            let added =
                crate::fresh::add_new_unit(chunk, (1, fresh), tile, &mut out).unwrap().unwrap();
            out.truncate(added.length as usize);
            (out, added.unit_id)
        };
        let (chunk, carrier) = add(&chunk, &complex(4, u32::MAX), (5, 5));
        let (chunk, rider) = add(&chunk, &complex(0, carrier), (OFF_MAP, OFF_MAP));
        let mut out = vec![0u8; chunk.len() + 4];
        let length = super::board(&chunk, (carrier, rider), 3, &mut out).unwrap().unwrap();
        out.truncate(length as usize);
        let mut seen = Vec::new();
        players::read(&out, &mut |_| {}, &mut |u| seen.push(u)).unwrap();
        let held = seen.iter().find(|u| u.unit_id == carrier).unwrap();
        assert_eq!(held.links.occupant_count, 1, "one aboard");
        let at = held.links.occupants_at as usize;
        assert_eq!(u32::from_le_bytes(out[at..at + 4].try_into().unwrap()), rider);
        let at = held.links.room_at as usize;
        assert_eq!(i32::from_le_bytes(out[at..at + 4].try_into().unwrap()), 1, "room 4 − 3");
        let aboard = seen.iter().find(|u| u.unit_id == rider).unwrap();
        assert_eq!((aboard.tile_x, aboard.links.holder), (OFF_MAP, carrier), "held off the map");
        let mut again = vec![0u8; out.len() + 4];
        assert_eq!(super::board(&out, (carrier, rider + 1), 3, &mut again), Ok(None), "short");
    }

    /// A unit on the ground put down aboard is off the map and names its carrier; put down on a
    /// tile again it stands there turned as the rows say, held by none; an unknown id is no
    /// unit (`EESEAMoveUnit::Execute` 00597472, `crate::put_down`).
    #[test]
    fn a_unit_is_put_down_aboard_and_on_the_ground() {
        use crate::put_down::{Place, put_down};
        use std::{vec, vec::Vec};
        let mut chunk = vec![0u8; 1 << 16];
        let length = crate::blank::players_chunk(2, &[], &mut chunk).unwrap() as usize;
        chunk.truncate(length);
        let mut out = vec![0u8; chunk.len() + 1024];
        let unit = complex(0, u32::MAX);
        let added =
            crate::fresh::add_new_unit(&chunk, (1, &unit), (5, 5), &mut out).unwrap().unwrap();
        out.truncate(added.length as usize);
        let before = out.clone();
        let read = |chunk: &[u8]| {
            let mut seen = Vec::new();
            players::read(chunk, &mut |_| {}, &mut |u| seen.push(u)).unwrap();
            seen[0]
        };
        let rows = [0.0, -1.0, 0.0, 8.5, 1.0, 0.0, 0.0, 9.5, 0.0, 0.0, 1.0, 2.0];
        let aboard = Place { tile: (OFF_MAP, OFF_MAP), rows, holder: Some(77) };
        assert_eq!(put_down(&mut out, added.unit_id, &aboard), Ok(true));
        let held = read(&out);
        assert_eq!((held.tile_x, held.links.holder), (OFF_MAP, 77), "held off the map");
        let ground = Place { tile: (8, 9), rows, holder: None };
        assert_eq!(put_down(&mut out, added.unit_id, &ground), Ok(true));
        let stood = read(&out);
        assert_eq!((stood.tile_x, stood.tile_y, stood.links.holder), (8, 9, u32::MAX));
        assert_eq!(stood.transform.unwrap()[..12], rows, "turned and placed as the rows say");
        assert_eq!(out.len(), before.len(), "nothing grew");
        let differ = out.iter().zip(&before).filter(|(a, b)| a != b).count();
        assert!(differ <= 8 + 48, "only the tile and the rows: {differ} bytes");
        assert_eq!(put_down(&mut out, added.unit_id + 1, &ground), Ok(false), "no such unit");
    }
}
