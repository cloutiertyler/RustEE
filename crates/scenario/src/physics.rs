//! The multiplayer chunk (kind 8, `EEPMultiplayerHelper::Restore` 0053e982): the physics
//! object's state, which carries the game clock, then eight words for the communications layer
//! (`notes/saved-games-format.md` 3).
//!
//! ```text
//! RTSPhysics::Restore (005531fc):  u32, u32, u8, f32, u32 interval, u32 rate, u32 ticks run,
//!                                  u32, u8, u8                                     31 bytes
//! EEPhysics::Restore  (0054664b):  u32 physics tick, 4 x f32, f32 ms per tick, 2 x u32 times,
//!                                  6 x u32 counters, f32 game clock (ms), u32, u32, u8, f32,
//!                                  u8, u8, u8, and from version 0.0xcf a last u8   76/77 bytes
//! u32 x 8 (the client's +0xbc and the server's +0x178 among them)
//! ```

use crate::{Cursor, Error};

/// The bytes after the physics: eight words.
const TAIL_BYTES: u32 = 4 * 8;

/// What a scenario or saved game keeps of the physics.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Physics {
    /// The synchronized generator's state word (`RTSPhysics+0x18`, `URandom`; `notes/parity.md`
    /// 5.4) **[sure]**: whatever the editor left in a scenario, the live state in a saved game.
    pub random_state: u32,
    /// The timer interval in milliseconds (`+0x54`, `floor(1000 / rate)`) **[sure]**.
    pub interval_milliseconds: u32,
    /// Physics ticks per real second (`+0x58`) **[sure]**.
    pub rate: u32,
    /// Ticks run (`+0x5c`).
    pub ticks_run: u32,
    /// Physics ticks granted and not yet run (`EEPhysics+0xb8`, one taken by each
    /// `EEPhysics::Update` 00546c63): the game loaded runs them before it reads its first
    /// communications tick **[sure, `cargo oracle`, 2026-12-22]**.
    pub owed_ticks: u32,
    /// The current physics tick (`EEPhysics+0x80`), counted since the editor or game started.
    pub physics_tick: u32,
    /// Physics ticks per game second, `rate / speed` (`+0x88`) **[sure]**.
    pub ticks_per_game_second: f32,
    /// Game milliseconds per physics tick, `1000 · speed / rate` (`+0x98`) **[sure]**.
    pub milliseconds_per_tick: f32,
    /// The game clock in milliseconds (`+0x94`; the integer clock `+0xd0` is it truncated)
    /// **[sure]**. Zero in every campaign scenario: a scenario starts at time 0.
    pub game_milliseconds: f32,
    /// The area effects' beat accumulator in game milliseconds (`+0x9c`,
    /// `UpdateAreaEffectBeat_00547742`: the step added each tick, 2000 taken off when it
    /// reaches 2000) **[sure]**.
    pub area_beat_milliseconds: f32,
    /// `+0xe3..+0xe5`: the civilization timer runs, and its warnings at 4:00 and 4:30 were sent
    /// (`EEPhysics::UpdateCivilizationTimer_0054778a`) **[sure]**.
    pub civilization_timer: [u8; 3],
    /// `+0xe6`: the game had ended (`EEPhysics::EndGame_00545d2a`), so its ticks only draw.
    /// False in a file older than 0.0xcf, which has no such byte.
    pub ended: bool,
    /// The eight words of the communications layer, in file order **[gap]**.
    pub communications: [u32; 8],
}

/// Reads a whole unpacked multiplayer chunk of version `(major, minor)`, which must end exactly
/// at its last byte.
pub fn read(chunk: &[u8], (major, minor): (u32, u32)) -> Result<Physics, Error> {
    let mut cursor = Cursor { bytes: chunk, offset: 0 };
    let random_state = cursor.u32()?;
    cursor.take(4 + 1 + 4)?; // `+0x28`, a byte read and dropped, `+0x50` (the tick in seconds).
    let interval_milliseconds = cursor.u32()?;
    let rate = cursor.u32()?;
    let ticks_run = cursor.u32()?;
    cursor.take(4 + 1 + 1)?; // `+0x64`, `+0x68`, `+0x69`.
    assert_eq!(cursor.offset, 31, "RTSPhysics::Restore's fields");
    let physics_tick = cursor.u32()?;
    cursor.take(4)?; // `+0x84`.
    let ticks_per_game_second = cursor.f32()?;
    cursor.take(4 + 4)?; // `+0x8c` (seconds per tick), `+0x90`.
    let milliseconds_per_tick = cursor.f32()?;
    cursor.take(4 * 2 + 4)?; // Two timestamps, then `+0xb4`.
    let owed_ticks = cursor.u32()?;
    assert_eq!(cursor.offset, OWED_TICKS_AT + 4, "the owed ticks where they are written");
    cursor.take(4 * 4)?; // `+0xbc..+0xc8`.
    let game_milliseconds = cursor.f32()?;
    assert_eq!(cursor.offset, GAME_CLOCK_AT + 4, "the clock where it is written");
    cursor.take(4 + 4 + 1)?; // `+0xd8`, `+0xdc`, `+0xe0`.
    let area_beat_milliseconds = cursor.f32()?;
    assert_eq!(cursor.offset, AREA_BEAT_AT + 4, "the beat where it is written");
    let civilization_timer = [cursor.u8()?, cursor.u8()?, cursor.u8()?];
    assert_eq!(cursor.offset, CIVILIZATION_TIMER_AT + 3, "the timer where it is written");
    // `EEPhysics::Restore` reads `+0xe6` only from version 0.0xcf on.
    let (physics_bytes, ended) =
        if major != 0 || minor >= 0xcf { (77, cursor.u8()? != 0) } else { (76, false) };
    assert_eq!(cursor.offset, 31 + physics_bytes, "EEPhysics::Restore's fields");
    let mut communications = [0u32; 8];
    let before = cursor.offset;
    for word in &mut communications {
        *word = cursor.u32()?;
    }
    if !cursor.at_end() {
        return Err(Error::Malformed);
    }
    assert_eq!(cursor.offset - before, TAIL_BYTES, "the eight words");
    assert!(cursor.offset == 31 + 76 + TAIL_BYTES || cursor.offset == 31 + 77 + TAIL_BYTES);
    Ok(Physics {
        random_state,
        interval_milliseconds,
        rate,
        ticks_run,
        owed_ticks,
        physics_tick,
        ticks_per_game_second,
        milliseconds_per_tick,
        game_milliseconds,
        area_beat_milliseconds,
        civilization_timer,
        ended,
        communications,
    })
}

/// Where the game clock (`+0x94`) lies in a chunk of version `(major, minor)`: after the 31
/// bytes of `RTSPhysics` and 56 of `EEPhysics`. The same whatever the version.
pub const GAME_CLOCK_AT: u32 = 31 + 4 * 14;
/// Where the area effects' beat (`+0x9c`) lies: after the clock, two words and a byte.
pub const AREA_BEAT_AT: u32 = GAME_CLOCK_AT + 4 + 4 + 4 + 1;

/// Where the civilization timer's three flags (`+0xe3..+0xe5`) lie: after the beat; the end's
/// byte (`+0xe6`, from version 0.0xcf on) follows them.
pub const CIVILIZATION_TIMER_AT: u32 = AREA_BEAT_AT + 4;

/// Sets what a game in play changes in an unpacked multiplayer chunk beside its clock and its
/// generator, in place: the area effects' beat, the civilization timer's flags and, in a chunk
/// of version 0.0xcf on, whether the game had ended (`EEPhysics::Save`, the fields
/// `EEPhysics::Restore` reads back). Refused unless the chunk reads; an ended game in an older
/// chunk, which has no byte for it, is refused too.
pub fn set_play_state(
    chunk: &mut [u8],
    version: (u32, u32),
    (area_beat_milliseconds, civilization_timer, ended): (f32, [u8; 3], bool),
) -> Result<(), Error> {
    let before = read(chunk, version)?;
    let has_end = version.0 != 0 || version.1 >= 0xcf;
    let beat_ok = area_beat_milliseconds.is_finite() && area_beat_milliseconds >= 0.0;
    if !beat_ok || civilization_timer.iter().any(|f| *f > 1) || ended && !has_end {
        return Err(Error::Malformed);
    }
    let beat = crate::index(AREA_BEAT_AT);
    chunk[beat..beat + 4].copy_from_slice(&area_beat_milliseconds.to_le_bytes());
    let timer = crate::index(CIVILIZATION_TIMER_AT);
    chunk[timer..timer + 3].copy_from_slice(&civilization_timer);
    if has_end {
        chunk[timer + 3] = u8::from(ended);
    }
    let after = read(chunk, version)?;
    assert_eq!(after.area_beat_milliseconds.to_bits(), area_beat_milliseconds.to_bits());
    assert_eq!((after.civilization_timer, after.ended), (civilization_timer, ended));
    assert_eq!(after.game_milliseconds.to_bits(), before.game_milliseconds.to_bits());
    Ok(())
}

/// Sets the game clock of an unpacked multiplayer chunk, in place, as a saved game made that
/// many milliseconds into play would hold it. Refused unless the chunk reads.
pub fn set_game_milliseconds(
    chunk: &mut [u8],
    version: (u32, u32),
    milliseconds: f32,
) -> Result<(), Error> {
    read(chunk, version)?;
    if !milliseconds.is_finite() || milliseconds < 0.0 {
        return Err(Error::Malformed);
    }
    let at = crate::index(GAME_CLOCK_AT);
    assert!(at + 4 <= chunk.len(), "the clock lies inside a chunk that reads");
    chunk[at..at + 4].copy_from_slice(&milliseconds.to_le_bytes());
    let read_back = read(chunk, version)?.game_milliseconds;
    assert_eq!(read_back.to_bits(), milliseconds.to_bits(), "written where it is read");
    assert!(read_back >= 0.0);
    Ok(())
}

/// Where the ticks still owed (`+0xb8`) lie: after the current tick, five floats, two timestamps
/// and `+0xb4`. The same whatever the version.
pub const OWED_TICKS_AT: u32 = 31 + 4 * 9;

/// Sets the physics ticks a game loaded from an unpacked multiplayer chunk has still to run
/// before its first communications tick, in place. Refused unless the chunk reads.
pub fn set_owed_ticks(chunk: &mut [u8], version: (u32, u32), ticks: u32) -> Result<(), Error> {
    let before = read(chunk, version)?;
    let at = crate::index(OWED_TICKS_AT);
    chunk[at..at + 4].copy_from_slice(&ticks.to_le_bytes());
    let after = read(chunk, version)?;
    assert_eq!(after.owed_ticks, ticks, "written where it is read");
    assert_eq!(after.game_milliseconds.to_bits(), before.game_milliseconds.to_bits());
    Ok(())
}

/// Where the current physics tick (`+0x80`) lies: before the five floats, two timestamps and
/// `+0xb4` that lead to the owed ticks. The same whatever the version.
pub const PHYSICS_TICK_AT: u32 = OWED_TICKS_AT - 4 * 9;

/// Sets the current physics tick of an unpacked multiplayer chunk, in place. Refused unless the
/// chunk reads.
pub fn set_physics_tick(chunk: &mut [u8], version: (u32, u32), tick: u32) -> Result<(), Error> {
    let before = read(chunk, version)?;
    let at = crate::index(PHYSICS_TICK_AT);
    chunk[at..at + 4].copy_from_slice(&tick.to_le_bytes());
    let after = read(chunk, version)?;
    assert_eq!(after.physics_tick, tick, "written where it is read");
    assert_eq!(after.owed_ticks, before.owed_ticks, "and nothing else");
    Ok(())
}

/// Sets the synchronized generator's state word (the chunk's first word, `RTSPhysics+0x18`) of
/// an unpacked multiplayer chunk, in place. Refused unless the chunk reads.
pub fn set_random_state(chunk: &mut [u8], version: (u32, u32), state: u32) -> Result<(), Error> {
    let before = read(chunk, version)?;
    assert!(chunk.len() >= 4, "a chunk that reads holds the word");
    chunk[..4].copy_from_slice(&state.to_le_bytes());
    let after = read(chunk, version)?;
    assert_eq!(after.random_state, state, "written where it is read");
    assert_eq!(after.game_milliseconds.to_bits(), before.game_milliseconds.to_bits());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chunk as a version 0.0xe7 game writes it, with recognisable values.
    fn chunk() -> [u8; 140] {
        let mut bytes = [0u8; 140];
        bytes[..4].copy_from_slice(&7u32.to_le_bytes());
        bytes[13..17].copy_from_slice(&22u32.to_le_bytes());
        bytes[17..21].copy_from_slice(&44u32.to_le_bytes());
        bytes[31..35].copy_from_slice(&203_950u32.to_le_bytes());
        bytes[39..43].copy_from_slice(&(44.0f32 / 1.5).to_le_bytes());
        bytes[51..55].copy_from_slice(&(1500.0f32 / 44.0).to_le_bytes());
        bytes[67..71].copy_from_slice(&15u32.to_le_bytes());
        bytes[87..91].copy_from_slice(&90_000.5f32.to_le_bytes());
        bytes[100..104].copy_from_slice(&1250.0f32.to_le_bytes());
        bytes[136..140].copy_from_slice(&0x324abu32.to_le_bytes());
        bytes
    }

    /// The rate, the step and the clock are read where the two restores put them, and the
    /// eight words follow; nothing may trail.
    #[test]
    fn the_physics_reads_field_by_field() {
        let bytes = chunk();
        let physics = read(&bytes, (0, 231)).unwrap();
        assert_eq!(
            (physics.random_state, physics.interval_milliseconds, physics.rate),
            (7, 22, 44)
        );
        assert_eq!(physics.physics_tick, 203_950);
        assert_eq!(physics.owed_ticks, 15, "+0xb8, after the ticks since the start");
        assert_eq!(physics.ticks_per_game_second, 44.0 / 1.5);
        assert_eq!(physics.milliseconds_per_tick, 1500.0 / 44.0);
        assert_eq!(physics.game_milliseconds, 90_000.5);
        assert_eq!(physics.area_beat_milliseconds, 1250.0, "+0x9c after the clock's neighbours");
        assert_eq!(physics.communications[7], 0x324ab);
        assert!(!physics.ended, "a game in play");
        let mut ended = bytes;
        ended[107] = 1;
        set_owed_ticks(&mut ended, (0, 231), 0).unwrap();
        assert_eq!(read(&ended, (0, 231)).unwrap().owed_ticks, 0, "run");
        set_physics_tick(&mut ended, (0, 231), 204_000).unwrap();
        assert_eq!(read(&ended, (0, 231)).unwrap().physics_tick, 204_000, "counted on");
        assert!(read(&ended, (0, 231)).unwrap().ended, "+0xe6, the last byte of the physics");
        assert_eq!(read(&bytes[..139], (0, 231)), Err(Error::Truncated));
        assert_eq!(read(&bytes[..139], (0, 0xce)).map(|p| p.communications[7]), Ok(0x324_ab00));
        let mut longer = [0u8; 141];
        longer[..140].copy_from_slice(&bytes);
        assert_eq!(read(&longer, (0, 231)), Err(Error::Malformed), "trailing");
    }

    /// The clock is written where it is read; a negative or infinite clock is refused.
    #[test]
    fn the_clock_can_be_set() {
        let mut bytes = chunk();
        set_game_milliseconds(&mut bytes, (0, 231), 1234.0).unwrap();
        assert_eq!(read(&bytes, (0, 231)).unwrap().game_milliseconds, 1234.0);
        assert_eq!(set_game_milliseconds(&mut bytes, (0, 231), -1.0), Err(Error::Malformed));
        assert_eq!(set_game_milliseconds(&mut bytes, (0, 231), f32::NAN), Err(Error::Malformed));
        assert_eq!(read(&bytes, (0, 231)).unwrap().rate, 44, "nothing else changed");
        set_random_state(&mut bytes, (0, 231), 0x1234_5678).unwrap();
        assert_eq!(read(&bytes, (0, 231)).unwrap().random_state, 0x1234_5678);
        assert_eq!(set_random_state(&mut bytes[..139], (0, 231), 1), Err(Error::Truncated));
    }

    /// The beat, the civilization timer's flags (`+0xe3..+0xe5`) and the end's byte are written
    /// where `EEPhysics::Restore` reads them; a chunk older than 0.0xcf has no end's byte, so an
    /// ended game is refused there, and a flag other than 0 or 1 is refused.
    #[test]
    fn the_play_state_can_be_set() {
        let mut bytes = chunk();
        assert_eq!(read(&bytes, (0, 231)).unwrap().civilization_timer, [0, 0, 0]);
        set_play_state(&mut bytes, (0, 231), (75.0, [1, 1, 0], true)).unwrap();
        let read_back = read(&bytes, (0, 231)).unwrap();
        assert_eq!(read_back.area_beat_milliseconds, 75.0);
        assert_eq!((read_back.civilization_timer, read_back.ended), ([1, 1, 0], true));
        assert_eq!((bytes[104], bytes[105], bytes[107]), (1, 1, 1), "+0xe3, +0xe4 and +0xe6");
        let old = &mut chunk()[..139];
        assert_eq!(set_play_state(old, (0, 0xce), (0.0, [0; 3], true)), Err(Error::Malformed));
        set_play_state(old, (0, 0xce), (0.0, [1, 0, 0], false)).unwrap();
        let refused = set_play_state(&mut bytes, (0, 231), (0.0, [2, 0, 0], false));
        assert_eq!(refused, Err(Error::Malformed));
    }
}
