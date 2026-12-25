//! A fresh unit entry, as the original's editor saves a unit its class has just made and nothing
//! has touched since (`notes/scenario-players-format.md` 6): `EESEAPlaceUnit::Execute`
//! (005994ef) builds the unit through `EEUnitClass::CreateUnit` (0061eb9d: `NewComplexUnit`,
//! `EEComplexUnit::Initialize` 005ed24b with `Reset(queues, 1)` 005ecd26, the class's
//! `InitializeUnit`, idle action 5000), and the save writes it field by field (`RTSUnit::Save`
//! 00628e8e, `EEUnit::Save` 00616ebf, `EEComplexUnit::Save` 005e6c29). Every field the
//! constructor and `Reset` set to a constant is written as that constant; the rest come from
//! the class, the owner's copy of its stats, or the unit as the world made it, which the caller
//! gathers into a [`Fresh`].
//!
//! A complex unit with one goal queue and no turrets takes 561 bytes, the commonest complex
//! entry in the campaigns; each further queue adds 13 bytes and each turret angle 4. A simple
//! unit (ambient objects and resources) takes 37.

use crate::players::{Added, TILE_MAX};
use crate::{Error, index};

/// The bytes of a complex entry with no goal queue and no turret: the simple part, the fixed
/// complex fields and the three-word list at `+0xcc`.
const COMPLEX_BASE_BYTES: u32 = 548;
/// One empty goal queue: its goal count, two words and a flag (`FUN_005f5d0c`).
const QUEUE_BYTES: u32 = 13;
/// A simple unit's entry.
pub const SIMPLE_BYTES: u32 = 37;
/// The most goal queues a class makes (the Airport's 4, `EEUnitClass_cpp_00620eed`) and the
/// most turrets a graphic gives.
pub const QUEUES_MAX: u32 = 4;
pub const TURRETS_MAX: u32 = 16;
/// The idle action every new complex unit enters (`InitializeUnit`'s `SetAction(5000)`).
pub const IDLE_ACTION: u32 = 5000;
/// "None" for the words `Reset` sets to −10000 (`+0x1a4`, `+0x1a8`, `+0xdc`, `+0xe0`, `+0x214`).
const NOWHERE: f32 = -10_000.0;
/// The production word with nothing in production.
const NOTHING_PRODUCED: u32 = 100_000;

const _: () = assert!(COMPLEX_BASE_BYTES + QUEUE_BYTES == 561, "the campaigns' idle entry");

/// What a fresh entry takes from its class, its owner's stats and the unit made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fresh {
    /// The `dbobjects` position.
    pub class_id: u32,
    /// The resource it holds (`+0x38`, class `+0x568`) and how much (`+0x40`, class `+0x56c`):
    /// set for resources and buildings, `(0, 0)` otherwise (`ResetUnitToFull`,
    /// `EEUCBuilding::InitializeUnit` 0060135e).
    pub resource: (u32, i32),
    /// The complex part, `None` for a simple unit (`class+0x4b0` 0 and not object 0xdf).
    pub complex: Option<FreshComplex>,
}

/// The fields of a complex entry that are not constants.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FreshComplex {
    /// The transformation (`+0x130`), row by row as the file keeps it: the facing and the
    /// translation where the unit stands.
    pub transform: [f32; 16],
    /// The model scale (`+0x174`, class `+0x42c`).
    pub scale: f32,
    /// The animation, its frame (`+0x260`, `+0x178`), the milliseconds carried into it
    /// (`+0x2fc`) and the hold flag (`+0x337`), as the idle action left them.
    pub animation: (u32, u32, u32, bool),
    /// The turret angles' count (the graphic's turrets; each angle starts at 0).
    pub turrets: u32,
    /// The bob phase `Reset` draws (`+0x220`, `URandom::Generate() × 2π`).
    pub bob_phase: f32,
    /// The speed's floor (`+0x21c`, `max(0, stats+0xbc)`).
    pub speed_floor: f32,
    /// A building (`+0x290` 1000).
    pub building: bool,
    /// The reload countdown (`+0x2a0`, `stats+0x138`).
    pub reload_milliseconds: i32,
    /// The room left aboard (`+0x2a4`, class `+0x54c`).
    pub transport_capacity: i32,
    /// The heal search interval (`+0x22c`, class `+0x4a4`).
    pub heal_search_seconds: f32,
    /// The ammunition (`+0x2e4`, class `+0x5a0`).
    pub ammunition: u32,
    /// The stance byte (`+0x334`, class `+0x613`).
    pub stance: u8,
    /// The garrison over its capacity (`+0x284` over class `+0x550`; 0 unless both are 1 or
    /// more).
    pub garrison_ratio: f32,
    /// The goal queues (`EEUnitClass_cpp_00620eed`: 4 for the Airport, 2 for buildings,
    /// airplanes and objects 0x7e and 0x7f, else 1), each empty.
    pub queues: u32,
    /// The mana over its maximum (1 when the class has mana) and the countdown to its next
    /// regeneration (`+0x2cc`, `stats+0x12c`).
    pub mana: (f32, i32),
    /// Cloaked (`+0x339`, class `+0x60e`; a gate is 1).
    pub cloaked: bool,
    /// A gate (`+0x33a` 1).
    pub gate: bool,
    /// The default stance's place in the behaviour table (`+0x208`, class `+0x414`; 8 for none).
    pub behavior: u32,
    /// The water mode (`+0x2e0`, `SetWaterMode(0)`: 2 or 3 for a class that may swim, by its
    /// movement kind).
    pub water_mode: i32,
    /// The chain's links (`+0x1cc`, the unit before, and `+0x1d0`, the unit after;
    /// `notes/actions.md` 7.1), `u32::MAX` for none: a gate's parts are linked as they are
    /// built (`FUN_006022e3`).
    pub chain: (u32, u32),
    /// The runway layout (`+0x26c`) of an Airport and of its pieces; 0 for any other.
    pub runway: u32,
    /// The holder (`+0x1d8`), `u32::MAX` for none: the carrier a unit placed aboard boards
    /// (`EEComplexUnit::LoadOccupant_005e8715`).
    pub holder: u32,
    /// The action (`+0x1e8`'s id): the idle action, or a gate door's Closed (15001).
    pub action: u32,
}

impl Fresh {
    /// The entry's length in bytes.
    pub fn bytes(&self) -> Result<u32, Error> {
        assert!(self.class_id < 1 << 16, "a dbobjects position");
        let Some(complex) = &self.complex else { return Ok(SIMPLE_BYTES) };
        if complex.queues == 0 || complex.queues > QUEUES_MAX || complex.turrets > TURRETS_MAX {
            return Err(Error::Malformed);
        }
        let bytes = COMPLEX_BASE_BYTES + complex.queues * QUEUE_BYTES + complex.turrets * 4;
        assert!(bytes >= 561, "at least one queue");
        assert!(bytes <= COMPLEX_BASE_BYTES + QUEUES_MAX * QUEUE_BYTES + TURRETS_MAX * 4);
        Ok(bytes)
    }

    /// Writes the entry for unit `unit_id` on `tile` into `entry`, which is [`Fresh::bytes`]
    /// long.
    pub fn write(&self, (x, y): (i32, i32), unit_id: u32, entry: &mut [u8]) {
        assert!(unit_id >> 24 < crate::players::PLAYER_COUNT_MAX, "an owner's number on top");
        let mut put = Put { bytes: entry, at: 0 };
        put.word(self.class_id);
        put.byte(1);
        put.byte(u8::from(self.complex.is_some()));
        put.int(x);
        put.int(y);
        put.word(unit_id);
        // `+0x28` (the deletion flag), a literal 0, `+0x2b` 1.
        put.bytes_of(&[0, 0, 1]);
        put.word(self.resource.0);
        put.float(1.0);
        put.int(self.resource.1);
        put.word(0);
        assert_eq!(put.at, SIMPLE_BYTES, "the simple part");
        if let Some(complex) = &self.complex {
            complex.write(&mut put);
        }
        assert_eq!(index(put.at), put.bytes.len(), "the whole entry written");
    }
}

impl FreshComplex {
    /// `EEComplexUnit::Save` after `EEUnit::Save`, for a fresh unit.
    fn write(&self, put: &mut Put<'_>) {
        assert_eq!(put.at, SIMPLE_BYTES, "after the simple part");
        assert!(self.transform.iter().all(|v| v.is_finite()), "a finite transformation");
        // 1 and 2: the production queue, the commands with `+0x2b`, the occupants, waypoints.
        put.words(&[0; 4]);
        // 3: position, transformation, `+0x342`, scale, frame, two orientations, `+0x1a4` and
        // `+0x1a8`, `+0x1c0`'s class, `+0x1c4`, `+0x1cc..+0x1d8`, the action.
        put.floats(&[0.0; 3]);
        put.floats(&self.transform);
        put.byte(0);
        put.float(self.scale);
        put.word(self.animation.1);
        put.floats(&[0.0; 6]);
        put.int(crate::players::OFF_MAP);
        put.int(crate::players::OFF_MAP);
        put.word(0);
        put.words(&[u32::MAX, self.chain.0, self.chain.1, u32::MAX, self.holder]);
        put.word(self.action);
        // 4: the turret angles.
        put.word(self.turrets);
        for _ in 0..self.turrets {
            put.float(0.0);
        }
        self.write_state(put);
        self.write_tail(put);
    }

    /// Steps 5 to 8: the unit's state words.
    fn write_state(&self, put: &mut Put<'_>) {
        assert!(self.speed_floor >= 0.0, "a floor at or above 0");
        put.floats(&[0.0, 0.0, self.bob_phase, self.speed_floor]);
        put.word(NOTHING_PRODUCED);
        put.word(self.animation.0);
        put.words(&[3, 5, self.runway]);
        put.floats(&[0.0, 1.0]);
        put.int(-1);
        put.words(&[0, 0]);
        put.float(0.0);
        put.int(self.reload_milliseconds);
        put.int(self.transport_capacity);
        put.words(&[0, 0, 0]);
        put.word(if self.building { 1000 } else { 0 });
        put.floats(&[self.heal_search_seconds, 0.0]);
        put.words(&[0, 0]);
        put.word(self.ammunition);
        put.word(self.animation.2);
        put.words(&[0, 0, 0, 0]);
        // 6: `+0x330` (u16), eight bytes, `+0x218`, `+0x33a`, `+0x1f8`, two words.
        put.bytes_of(&[0, 0, 0, self.stance, 1, u8::from(self.animation.3), 0, 1, 0, 1]);
        put.float(0.0);
        put.byte(u8::from(self.gate));
        put.words(&[u32::MAX, 0, 0]);
        // 7: `+0x1dc`, `+0x1e0`, the garrison ratio, `+0x288`, `+0x338`, `+0x274`.
        put.words(&[u32::MAX, u32::MAX]);
        put.float(self.garrison_ratio);
        put.word(0);
        put.byte(1);
        put.word(0);
        // 8: `+0x1fc`, `+0xdc`, `+0xe0`, `+0x341`, the colour, `+0x33d`, `+0x33c`, `+0x270`,
        // `+0x228`.
        put.word(u32::MAX);
        put.floats(&[NOWHERE, NOWHERE]);
        put.byte(0);
        put.floats(&[1.0, 1.0, 1.0]);
        put.bytes_of(&[0, 0]);
        put.word(0);
        put.float(0.0);
        assert!(put.at > SIMPLE_BYTES, "after the simple part");
    }

    /// Steps 9 to 13: the goal queues and the rest.
    fn write_tail(&self, put: &mut Put<'_>) {
        assert!(self.queues <= QUEUES_MAX, "a class's queues");
        put.word(self.queues);
        let queues_at = put.at;
        for _ in 0..self.queues {
            put.words(&[0, 0, 0]);
            put.byte(0);
        }
        assert_eq!(put.at - queues_at, self.queues * QUEUE_BYTES, "each queue empty");
        put.int(-1);
        put.int(-1);
        put.word(0);
        put.word(u32::MAX);
        put.word(0);
        put.float(1.0);
        put.bytes_of(&[0, 0]);
        put.words(&[0; 4]);
        // The path goal: no request (flag 1), the point (0, 0).
        put.byte(1);
        put.words(&[0, 0, 0, 0]);
        put.float(self.mana.0);
        put.int(self.mana.1);
        put.byte(u8::from(self.cloaked));
        put.floats(&[0.0; 3]);
        put.float(NOWHERE);
        put.word(self.behavior);
        put.bytes_of(&[0, 0]);
        put.word(u32::MAX);
        put.byte(0);
        // 13: the three-word list `+0xcc`, `+0x2dc`, the water mode, `+0x124`, `+0x31c`.
        put.words(&[3, 0, 0, 0]);
        put.word(0);
        put.int(self.water_mode);
        put.floats(&[0.0; 3]);
        put.word(0);
        assert!(self.queues >= 1, "a queue at least");
    }
}

/// Little-endian values into an entry of known length.
struct Put<'a> {
    bytes: &'a mut [u8],
    at: u32,
}

impl Put<'_> {
    fn bytes_of(&mut self, values: &[u8]) {
        let at = index(self.at);
        assert!(at + values.len() <= self.bytes.len(), "inside the entry");
        self.bytes[at..at + values.len()].copy_from_slice(values);
        self.at += u32::try_from(values.len()).expect("short");
        assert_eq!(&self.bytes[at..index(self.at)], values, "written");
    }
    fn byte(&mut self, value: u8) {
        let before = self.at;
        self.bytes_of(&[value]);
        assert_eq!(self.at, before + 1, "one byte");
    }
    fn word(&mut self, value: u32) {
        let before = self.at;
        self.bytes_of(&value.to_le_bytes());
        assert_eq!(self.at, before + 4, "one word");
    }
    fn int(&mut self, value: i32) {
        let before = self.at;
        self.bytes_of(&value.to_le_bytes());
        assert_eq!(self.at, before + 4, "one word");
    }
    fn float(&mut self, value: f32) {
        assert!(value.is_finite(), "entries hold finite floats");
        self.bytes_of(&value.to_le_bytes());
    }
    fn words(&mut self, values: &[u32]) {
        let before = self.at;
        values.iter().for_each(|v| self.word(*v));
        assert_eq!(index(self.at - before), values.len() * 4, "every word");
    }
    fn floats(&mut self, values: &[f32]) {
        let before = self.at;
        values.iter().for_each(|v| self.float(*v));
        assert_eq!(index(self.at - before), values.len() * 4, "every float");
    }
}

/// Adds a fresh unit (`fresh`) for player `owner` on `tile` of an unpacked players chunk,
/// written into `out`, with the id the owner's serial counter gives, as
/// [`crate::players::add_unit`] files it. `None` when the chunk has no such player.
pub fn add_new_unit(
    chunk: &[u8],
    (owner, fresh): (u32, &Fresh),
    (x, y): (i32, i32),
    out: &mut [u8],
) -> Result<Option<Added>, Error> {
    add_unit_as(chunk, (owner, fresh), ((x, y), None), out)
}

/// [`add_new_unit`] with the id `given`, when it is the owner's and free (the counter moves past
/// it), so that units a builder made and linked keep the ids their links name.
pub fn add_unit_as(
    chunk: &[u8],
    (owner, fresh): (u32, &Fresh),
    ((x, y), given): ((i32, i32), Option<u32>),
    out: &mut [u8],
) -> Result<Option<Added>, Error> {
    // A unit placed aboard a carrier stands off the map (`EESEAPlaceUnit::Execute`).
    let aboard = (x, y) == (crate::players::OFF_MAP, crate::players::OFF_MAP);
    if !aboard && (!(0..=TILE_MAX).contains(&x) || !(0..=TILE_MAX).contains(&y)) {
        return Err(Error::Malformed);
    }
    let bytes = fresh.bytes()?;
    assert!(bytes >= SIMPLE_BYTES, "an entry at least as long as a simple unit's");
    let mut write = |entry: &mut [u8], unit_id: u32| fresh.write((x, y), unit_id, entry);
    let added = crate::players::insert_entry(
        chunk,
        (owner, fresh.class_id),
        (x, y),
        given,
        (bytes, &mut write),
        out,
    )?;
    assert!(added.is_none_or(|a| a.unit_id >> 24 == owner), "the owner's number");
    assert!(given.is_none_or(|g| added.is_none_or(|a| a.unit_id == g)), "the id given");
    assert!(added.is_none_or(|a| index(a.length) == chunk.len() + index(bytes)), "grown");
    Ok(added)
}

/// Adds many fresh units for player `owner` at once, each on its tile on the map, with the ids
/// the owner's serial counter gives in their order: the chunk [`add_new_unit`] would leave called
/// once for each, in two passes over it rather than several for every unit. What it returns names
/// the first one's id, the others following it. `None` when the chunk has no such player or
/// there is nothing to add.
pub fn add_units(
    chunk: &[u8],
    owner: u32,
    units: &[(Fresh, (i32, i32))],
    out: &mut [u8],
) -> Result<Option<Added>, Error> {
    let on_map = |v: i32| (0..=TILE_MAX).contains(&v);
    if !units.iter().all(|(_, (x, y))| on_map(*x) && on_map(*y)) {
        return Err(Error::Malformed);
    }
    let count = u32::try_from(units.len()).map_err(|_| Error::TooLarge)?;
    if count == 0 {
        return Ok(None);
    }
    let size = |at: u32| units[index(at)].0.bytes();
    let mut write = |at: u32, entry: &mut [u8], unit_id: u32| {
        let (fresh, tile) = &units[index(at)];
        fresh.write(*tile, unit_id, entry);
    };
    let added = crate::players::insert_entries(chunk, (owner, count), (&size, &mut write), out)?;
    assert!(added.is_none_or(|a| a.unit_id >> 24 == owner), "the owner's number");
    assert!(added.is_none_or(|a| index(a.length) > chunk.len()), "grown");
    Ok(added)
}

/// Adds a fresh unit for each of `ids`, units a saved game's play made (none of them in the chunk,
/// all in [`crate::players::bucket_order`]), each as `fresh` describes it and on its tile,
/// under the id it has, in one pass over an unpacked players chunk however many there are.
/// Returns the new length and how many were added: a unit of a player the chunk lacks is left out.
pub fn add_units_as(
    chunk: &[u8],
    ids: &[u32],
    fresh: &dyn Fn(u32) -> (Fresh, (i32, i32)),
    out: &mut [u8],
) -> Result<(u32, u32), Error> {
    let aboard = (crate::players::OFF_MAP, crate::players::OFF_MAP);
    let on_map = |v: i32| (0..=TILE_MAX).contains(&v);
    let mut entry = |id: u32, room: Option<&mut [u8]>| {
        let (unit, tile) = fresh(id);
        if tile != aboard && !(on_map(tile.0) && on_map(tile.1)) {
            return Err(Error::Malformed);
        }
        if let Some(room) = room {
            unit.write(tile, id, room);
        }
        unit.bytes()
    };
    let (length, added) = crate::players::insert_given(chunk, ids, &mut entry, out)?;
    assert!(index(added) <= ids.len(), "each once at most");
    assert!(index(length) >= chunk.len(), "nothing lost");
    Ok((length, added))
}

/// A wall piece the editor's wall builder reshaped (`EEShapeWall` 00638628), patched in place in
/// an unpacked players chunk: complex unit `unit_id`'s animation started (`+0x260` the index,
/// `+0x178` the frame, `+0x2fc` nothing carried) and, when `turn` is given, its
/// transformation's upper left set to the turn `[c, −s; s, c]`, keeping its translation.
/// Returns whether a complex unit had that id.
pub fn reshape(
    chunk: &mut [u8],
    unit_id: u32,
    (animation, frame): (u32, u32),
    turn: Option<(f32, f32)>,
) -> Result<bool, Error> {
    let mut found = None;
    crate::players::read(chunk, &mut |_| {}, &mut |u| {
        if u.unit_id == unit_id && found.is_none() {
            found = Some(u);
        }
    })?;
    let Some(unit) = found else { return Ok(false) };
    let Some(position_at) = unit.position_at else { return Ok(false) };
    // The position (12), the transformation (64), the high byte, the scale, then the frame;
    // 40 bytes and the four link words on to the turret list, whose count leads it.
    let frame_at = index(position_at + 12 + 64 + 1 + 4);
    let turrets_at = frame_at + 4 + 40 + 20;
    let word = |chunk: &[u8], at: usize| {
        chunk.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let turrets = word(chunk, turrets_at).ok_or(Error::Malformed)?;
    if turrets > TURRETS_MAX {
        return Err(Error::Malformed);
    }
    let animation_at = turrets_at + 4 + index(turrets) * 4 + 20;
    let carried_at = animation_at - 20 + 104;
    if carried_at + 4 > chunk.len() {
        return Err(Error::Malformed);
    }
    chunk[frame_at..frame_at + 4].copy_from_slice(&frame.to_le_bytes());
    chunk[animation_at..animation_at + 4].copy_from_slice(&animation.to_le_bytes());
    chunk[carried_at..carried_at + 4].copy_from_slice(&0u32.to_le_bytes());
    if let Some((c, s)) = turn {
        let start = index(position_at + 12);
        for (slot, value) in [(0, c), (1, -s), (4, s), (5, c)] {
            chunk[start + slot * 4..start + slot * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
    }
    let mut again = None;
    crate::players::read(chunk, &mut |_| {}, &mut |u| {
        if u.unit_id == unit_id && again.is_none() {
            again = u.animation;
        }
    })?;
    let again = again.ok_or(Error::Malformed)?;
    assert_eq!((again.index, again.frame), (animation, frame), "the animation reads back");
    assert_eq!(again.carried_milliseconds, 0, "nothing carried");
    Ok(true)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    fn complex(queues: u32, turrets: u32) -> Fresh {
        let mut transform = [0.0f32; 16];
        (transform[0], transform[5], transform[10], transform[15]) = (1.0, 1.0, 1.0, 1.0);
        (transform[3], transform[7]) = (7.5, 9.5);
        Fresh {
            class_id: 2,
            resource: (0, 0),
            complex: Some(FreshComplex {
                transform,
                scale: 1.25,
                animation: (7, 3, 120, true),
                turrets,
                bob_phase: 2.0,
                speed_floor: 0.0,
                building: false,
                reload_milliseconds: 1500,
                transport_capacity: 0,
                heal_search_seconds: 3.0,
                ammunition: 0,
                stance: 2,
                garrison_ratio: 0.0,
                queues,
                mana: (1.0, 500),
                cloaked: false,
                gate: false,
                behavior: 1,
                water_mode: 0,
                chain: (0x0100_0004, 0x0100_0006),
                runway: 2,
                holder: u32::MAX,
                action: 15_001,
            }),
        }
    }

    /// A fresh complex entry is 561 bytes with one queue, 574 with two and four more with a
    /// turret, and the players chunk's reader reads it back: its tile, id, health, transform,
    /// animation, holder, mana and empty goal queues, ending where the entry ends.
    #[test]
    fn a_fresh_entry_reads_back() {
        assert_eq!(complex(1, 0).bytes(), Ok(561));
        assert_eq!(complex(2, 0).bytes(), Ok(574));
        assert_eq!(complex(1, 1).bytes(), Ok(565));
        assert_eq!(complex(0, 0).bytes(), Err(Error::Malformed));
        let simple = Fresh { class_id: 9, resource: (1, 400), complex: None };
        assert_eq!(simple.bytes(), Ok(SIMPLE_BYTES));
        for fresh in [complex(1, 0), complex(2, 1), simple] {
            let length = fresh.bytes().unwrap() as usize;
            let mut entry = [0u8; 1024];
            fresh.write((7, 9), 0x0100_0005, &mut entry[..length]);
            let mut cursor = crate::players::tests_cursor(&entry[..length]);
            let unit = crate::players::tests_unit(&mut cursor).unwrap();
            assert_eq!(unit.record, (0, u32::try_from(length).unwrap()), "read to its end");
            assert_eq!((unit.tile_x, unit.tile_y, unit.unit_id), (7, 9, 0x0100_0005));
            assert_eq!(unit.hit_points, 1.0);
            assert_eq!(unit.complex, fresh.complex.is_some());
            if let Some(c) = fresh.complex {
                assert_eq!(unit.transform, Some(c.transform));
                let animation = unit.animation.unwrap();
                assert_eq!((animation.index, animation.frame), (7, 3));
                assert_eq!((animation.carried_milliseconds, animation.held), (120, true));
                assert_eq!(unit.links.holder, u32::MAX, "held by none");
                assert_eq!((unit.links.container, unit.links.next), c.chain, "the chain");
                assert_eq!(unit.mana, Some((1.0, 500)));
                assert_eq!((unit.goal, unit.goal_count), (None, 0), "no goals");
                assert_eq!(unit.production_current, None, "nothing in production");
            }
        }
    }

    /// Many units added at once leave the chunk that adding them one by one leaves, byte for
    /// byte, over more of them than there are buckets; none is no chunk, and a tile off the map
    /// is refused.
    #[test]
    fn many_units_add_as_one_by_one() {
        use std::{vec, vec::Vec};
        let mut chunk = vec![0u8; 1 << 16];
        let length = crate::blank::players_chunk(2, &[], &mut chunk).unwrap() as usize;
        chunk.truncate(length);
        let simple = Fresh { class_id: 9, resource: (1, 400), complex: None };
        let units: Vec<(Fresh, (i32, i32))> = (0..300)
            .map(|at| (if at % 3 == 0 { complex(2, 1) } else { simple }, (at % 20, at / 20)))
            .collect();
        let mut one_by_one = chunk.clone();
        for (fresh, tile) in &units {
            let mut out = vec![0u8; one_by_one.len() + 1024];
            let added = add_new_unit(&one_by_one, (1, fresh), *tile, &mut out).unwrap().unwrap();
            out.truncate(added.length as usize);
            one_by_one = out;
        }
        let mut out = vec![0u8; one_by_one.len()];
        let added = add_units(&chunk, 1, &units, &mut out).unwrap().unwrap();
        assert_eq!(added.length as usize, one_by_one.len());
        assert!(out == one_by_one, "the same chunk");
        assert_eq!(add_units(&chunk, 1, &[], &mut out), Ok(None));
        assert_eq!(add_units(&chunk, 1, &[(simple, (-1, 0))], &mut out), Err(Error::Malformed));
        let mut short = vec![0u8; one_by_one.len() - 1];
        assert_eq!(add_units(&chunk, 1, &units, &mut short), Err(Error::OutputSmall));
    }

    /// Units given with ids of their own, of two players and scattered over the buckets, some
    /// with none between, leave the chunk that filing them one by one leaves, byte for byte,
    /// with each owner's counter past its highest id; a player the chunk lacks is left out, and
    /// room a byte short is refused.
    #[test]
    fn given_ids_add_as_one_by_one() {
        use std::{vec, vec::Vec};
        let mut chunk = vec![0u8; 1 << 16];
        let length = crate::blank::players_chunk(3, &[], &mut chunk).unwrap() as usize;
        chunk.truncate(length);
        let simple = Fresh { class_id: 9, resource: (1, 400), complex: None };
        let made = |id: u32| {
            let at = i32::try_from(id & 0xff).unwrap();
            (if id % 3 == 0 { complex(2, 1) } else { simple }, (at, at / 2))
        };
        let mut ids: Vec<u32> =
            (0..200u32).map(|at| ((1 + at % 2) << 24) | (at * 37 + 5)).collect();
        ids.sort_by_key(|id| crate::players::bucket_order(*id));
        let mut one_by_one = chunk.clone();
        for id in &ids {
            let (fresh, tile) = made(*id);
            let mut out = vec![0u8; one_by_one.len() + 1024];
            let added = add_unit_as(&one_by_one, (id >> 24, &fresh), (tile, Some(*id)), &mut out);
            out.truncate(added.unwrap().unwrap().length as usize);
            one_by_one = out;
        }
        let mut out = vec![0u8; one_by_one.len()];
        let with_stranger = [&ids[..], &[(32 << 24) | 1]].concat();
        let (length, added) = add_units_as(&chunk, &with_stranger, &made, &mut out).unwrap();
        assert_eq!((length as usize, added), (one_by_one.len(), 200));
        assert!(out == one_by_one, "the same chunk");
        let mut short = vec![0u8; one_by_one.len() - 1];
        assert_eq!(add_units_as(&chunk, &ids, &made, &mut short), Err(Error::OutputSmall));
    }
}
