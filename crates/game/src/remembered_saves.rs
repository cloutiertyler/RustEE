//! The remembered units in saved games (`notes/world.md` 4.4.1): the original's doppelgangers
//! restored from its files, and the port's memory written into and read from its own saves.
//!
//! **The original's files.** `EETile::Restore` (00516c5a) reads each tile's objects through
//! `FUN_0040dff9`: a kind byte (0 a plain `EEDoppelganger`, otherwise complex), then
//! `EEDoppelganger::Restore` (005f3bd6: the unit's id `+8`, the remembering player's number
//! `+0xc`) and for a complex one `EEComplexDoppelganger::Restore` (004067a0: the
//! transformation, the graphic `+0x50`, hit points or amount `+0x5c`, animation `+0x68`, frame
//! `+0x54`, scale `+0x58`, the footprint's corner `+0x60`, `+0x64`, and from 0.0xe6 the waiting
//! flag `+0x6c`); `RepairPointers` (005f3c09) turns the id and the number back into the unit and
//! the player. One doppelganger object lies on every tile of its unit's footprint (and an
//! airport's runway squares, `ForEachTileUnderUnitAddDoppelganger_0040e2ab`), so each tile
//! saves it again; the restore here keeps one memory a player and unit, the first met in the
//! file's order (`scenario::map_fields::doppelgangers`). A doppelganger whose unit or player the
//! world lacks is dropped, as `RepairPointers` would leave it pointing nowhere. A plain one
//! keeps nothing of its own: it draws its unit as the unit is ([`snapshot`]).
//!
//! **The port's saves** **[port]**. The memory is not world state (nothing in the simulation
//! reads it), so it travels beside the world in `crate::save::save_game_remembering`'s
//! container: a count, then each memory's fields, [`MEMORY_BYTES`] each, little-endian.

use crate::remembered::{Memory, Remembered, footprint, snapshot};
use crate::world::{PLAYER_COUNT_MAX, World};
use scenario::map_fields::Doppelganger;

/// The bytes one memory takes in the port's saves.
pub const MEMORY_BYTES: u32 = 47;
/// A runway layout byte for none.
const NO_RUNWAY: u8 = 0xff;
/// The largest footprint a memory holds.
const SIZE_MAX: u8 = 16;

const _: () = assert!(PLAYER_COUNT_MAX <= 32, "a player a bit of a slot's mask");

impl Memory<'_> {
    /// Takes up the original's saved doppelgangers (`EETile::Restore` 00516c5a, in the file's
    /// order) as the memory of a world just loaded from the same file: one memory a player and
    /// unit, after what the memory already holds. Returns the memories restored.
    pub fn restore(&mut self, world: &World<'_>, records: &[Doppelganger]) -> u32 {
        let units = world.units().len();
        assert!(units <= self.slots.len(), "a record a unit slot");
        // Each slot's `seen` marks the players restored for its unit while this runs.
        for slot in &mut self.slots[..units] {
            slot.seen = 0;
        }
        let before = self.count;
        for record in records {
            let Ok(player) = u8::try_from(record.player) else { continue };
            if usize::from(player) >= PLAYER_COUNT_MAX || world.player(player).is_none() {
                continue;
            }
            let Some(index) = world.index_of(record.unit_id) else { continue };
            let slot = &mut self.slots[crate::map::index(index)];
            if slot.seen & 1 << player != 0 {
                continue;
            }
            slot.seen |= 1 << player;
            let unit = world.units()[crate::map::index(index)];
            let entry = restored(world, &unit, player, record);
            self.push(entry);
        }
        // The slots are learnt afresh at the next update.
        for slot in &mut self.slots[..units] {
            *slot = crate::remembered::Slot::default();
        }
        assert!(self.count >= before, "only adds");
        assert!(self.count as usize <= self.entries.len(), "within the table");
        self.count - before
    }
}

/// The memory a doppelganger of `unit` held by `player` restores: a complex one as the file
/// kept it, a plain one following its unit.
fn restored(
    world: &World<'_>,
    unit: &crate::units::Unit,
    player: u8,
    record: &Doppelganger,
) -> Remembered {
    let mut entry = snapshot(world, unit, player);
    let Some(complex) = record.complex else {
        entry.complex = false;
        return entry;
    };
    let (_, size, _) = footprint(world, unit);
    let t = complex.transformation;
    let corner = (complex.word_60, complex.word_64);
    let side = i32::try_from(world.map().side()).expect("a bounded grid");
    let on_grid = (0..side).contains(&corner.0) && (0..side).contains(&corner.1);
    if on_grid {
        let (x, y) = (corner.0.unsigned_abs(), corner.1.unsigned_abs());
        entry.tile =
            (u16::try_from(x).expect("on the grid"), u16::try_from(y).expect("on the grid"));
    }
    if t[3].is_finite() && t[7].is_finite() && t[11].is_finite() {
        (entry.x, entry.y, entry.z) = (t[3], t[7], t[11]);
    }
    entry.yaw = crate::original::facing(&t).unwrap_or(entry.yaw);
    entry.graphic = complex.word_50;
    entry.health = u32::from_ne_bytes(complex.word_5c.to_ne_bytes());
    entry.animation = u8::try_from(complex.word_68).unwrap_or(0);
    entry.frame = u16::try_from(complex.word_54).unwrap_or(0);
    if complex.float_58.is_finite() {
        entry.scale = complex.float_58;
    }
    entry.waiting = complex.byte_6c != 0;
    entry.complex = true;
    assert!(entry.size >= 1, "a footprint");
    assert!(u32::from(entry.size) == size, "the unit's footprint");
    entry
}

/// Writes `entries` into `out` (a count, then each memory); returns the bytes written, or how
/// many it needs when `out` is too small.
pub fn encode(entries: &[Remembered], out: &mut [u8]) -> Result<u32, u32> {
    let count = u32::try_from(entries.len()).expect("a bounded memory");
    let needed = count.checked_mul(MEMORY_BYTES).and_then(|n| n.checked_add(4)).expect("bounded");
    if out.len() < crate::map::index(needed) {
        return Err(needed);
    }
    out[..4].copy_from_slice(&count.to_le_bytes());
    let mut at = 4usize;
    for entry in entries {
        let mut put = |bytes: &[u8]| {
            out[at..at + bytes.len()].copy_from_slice(bytes);
            at += bytes.len();
        };
        put(&entry.id.to_le_bytes());
        put(&[entry.player, entry.owner]);
        put(&entry.class.to_le_bytes());
        put(&entry.graphic.to_le_bytes());
        put(&entry.health.to_le_bytes());
        put(&[entry.animation]);
        put(&entry.frame.to_le_bytes());
        for value in [entry.scale, entry.x, entry.y, entry.z, entry.yaw] {
            put(&value.to_le_bytes());
        }
        put(&[u8::from(entry.waiting), u8::from(entry.complex)]);
        put(&entry.tile.0.to_le_bytes());
        put(&entry.tile.1.to_le_bytes());
        put(&[entry.size, entry.runway.unwrap_or(NO_RUNWAY)]);
    }
    assert_eq!(at, crate::map::index(needed), "every field written");
    assert!(entries.iter().all(|e| usize::from(e.player) < PLAYER_COUNT_MAX), "players' memories");
    Ok(needed)
}

/// Reads an [`encode`]d memory into `entries`, keeping as many as it holds; returns how many
/// were kept, or `None` when the bytes are not a memory: cut short, trailing, or holding a
/// value no memory holds.
pub fn decode(bytes: &[u8], entries: &mut [Remembered]) -> Option<u32> {
    let count = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?);
    let needed = count.checked_mul(MEMORY_BYTES)?.checked_add(4)?;
    if bytes.len() != crate::map::index(needed) {
        return None;
    }
    let mut kept = 0u32;
    for at in 0..count {
        let start = 4 + crate::map::index(at * MEMORY_BYTES);
        let entry = decode_one(&bytes[start..start + crate::map::index(MEMORY_BYTES)])?;
        if let Some(slot) = entries.get_mut(crate::map::index(kept)) {
            *slot = entry;
            kept += 1;
        }
    }
    assert!(kept <= count, "no more than were saved");
    assert!(crate::map::index(kept) <= entries.len(), "within the table");
    Some(kept)
}

/// One memory's fields, as [`encode`] writes them.
fn decode_one(bytes: &[u8]) -> Option<Remembered> {
    assert_eq!(bytes.len(), crate::map::index(MEMORY_BYTES), "one memory's bytes");
    let word = |at: usize| [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]];
    let half = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    let float = |at: usize| f32::from_le_bytes(word(at));
    let (player, waiting, complex, size, runway) =
        (bytes[4], bytes[39], bytes[40], bytes[45], bytes[46]);
    let floats = [float(19), float(23), float(27), float(31), float(35)];
    let valid = usize::from(player) < PLAYER_COUNT_MAX
        && usize::from(bytes[5]) < PLAYER_COUNT_MAX
        && waiting <= 1
        && complex <= 1
        && (1..=SIZE_MAX).contains(&size)
        && (runway <= crate::behavior::airports::layout::WEST || runway == NO_RUNWAY)
        && floats.iter().all(|f| f.is_finite());
    if !valid {
        return None;
    }
    let entry = Remembered {
        id: u32::from_le_bytes(word(0)),
        player,
        owner: bytes[5],
        class: half(6),
        graphic: i32::from_le_bytes(word(8)),
        health: u32::from_le_bytes(word(12)),
        animation: bytes[16],
        frame: half(17),
        scale: floats[0],
        x: floats[1],
        y: floats[2],
        z: floats[3],
        yaw: floats[4],
        waiting: waiting == 1,
        complex: complex == 1,
        tile: (half(41), half(43)),
        size,
        runway: (runway != NO_RUNWAY).then_some(runway),
    };
    assert!(entry.size >= 1, "a footprint");
    assert!(usize::from(entry.player) < PLAYER_COUNT_MAX, "a player's");
    Some(entry)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::remembered::Slot;
    use crate::world::tests::Fixture;
    use scenario::map_fields::Complex;
    use std::vec;

    /// A memory written and read back is the same, each field in place; a save cut short, with
    /// a byte too many, or naming a player beyond the slots is refused, and a table smaller than
    /// the save keeps its first memories.
    #[test]
    fn a_memory_round_trips() {
        let first = Remembered {
            id: 0x0200_0011,
            player: 1,
            owner: 2,
            class: 66,
            graphic: -3,
            health: AMOUNT_BIT_TEST,
            animation: 5,
            frame: 300,
            scale: 1.5,
            x: 10.5,
            y: 11.25,
            z: 0.75,
            yaw: -1.0,
            waiting: true,
            complex: true,
            tile: (9, 10),
            size: 2,
            runway: Some(3),
        };
        let second = Remembered { id: 7, runway: None, complex: false, waiting: false, ..first };
        let mut out = vec![0u8; 200];
        assert_eq!(encode(&[first, second], &mut out[..10]), Err(4 + 2 * MEMORY_BYTES));
        let length = encode(&[first, second], &mut out).unwrap() as usize;
        assert_eq!(length, 4 + 2 * MEMORY_BYTES as usize);
        let mut back = vec![Remembered::default(); 4];
        assert_eq!(decode(&out[..length], &mut back), Some(2));
        assert_eq!((back[0], back[1]), (first, second), "every field in place");
        assert_eq!(decode(&out[..length - 1], &mut back), None, "cut short");
        assert_eq!(decode(&out[..length + 1], &mut back), None, "a byte too many");
        let mut one = vec![Remembered::default(); 1];
        assert_eq!(decode(&out[..length], &mut one), Some(1), "the first kept");
        assert_eq!(one[0], first);
        out[4 + 4] = 40;
        assert_eq!(decode(&out[..length], &mut back), None, "no such player");
    }

    const AMOUNT_BIT_TEST: u32 = crate::remembered::AMOUNT_BIT | 20;

    /// The original's doppelgangers of a building, saved on each of its tiles, restore as one
    /// memory a player, with the file's hit points, corner, place and waiting flag; a plain one
    /// of a tree follows the tree; one of a unit or a player the world lacks is dropped.
    #[test]
    fn saved_doppelgangers_restore_once_a_player() {
        let mut fixture = Fixture::sized(40);
        fixture.players = 3;
        fixture.classes[4].unit_class = 2;
        for class in &mut fixture.classes[1..] {
            class.model_scale = 1.0;
        }
        let mut world = fixture.world(2);
        let building = world.spawn(2, 4, 40.5, 40.5, None).unwrap();
        let tree = world.spawn(0, 3, 30.5, 30.5, None).unwrap();
        let mut transformation = [0.0f32; 16];
        (transformation[3], transformation[7], transformation[11]) = (40.5, 40.5, 1.0);
        (transformation[1], transformation[5]) = (0.0, 1.0);
        let complex = Complex {
            transformation,
            word_50: 77,
            word_5c: 123,
            word_68: 0,
            word_54: 4,
            float_58: 1.0,
            word_60: 39,
            word_64: 39,
            byte_6c: 0,
        };
        let of = |unit_id, player, complex| Doppelganger { unit_id, player, complex };
        let records = [
            of(building, 1, Some(complex)),
            of(building, 1, Some(complex)),
            of(tree, 1, None),
            of(0x0700_0001, 1, None),
            of(building, 9, Some(complex)),
        ];
        let (mut entries, mut slots) = (vec![Remembered::default(); 8], vec![Slot::default(); 8]);
        let mut memory = Memory::new(&mut entries, &mut slots);
        assert_eq!(memory.restore(&world, &records), 2, "one a player and unit");
        let kept = memory.remembered()[0];
        assert_eq!((kept.id, kept.player, kept.health, kept.tile), (building, 1, 123, (39, 39)));
        assert_eq!((kept.graphic, kept.frame, kept.z), (77, 4, 1.0), "as the file kept it");
        assert!(kept.complex && !kept.waiting, "a finished building's");
        let plain = memory.remembered()[1];
        assert_eq!((plain.id, plain.complex), (tree, false), "the tree followed as it is");
        assert!(memory.slots.iter().all(|s| !s.known), "learnt afresh at the next update");
    }
}
