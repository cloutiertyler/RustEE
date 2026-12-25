//! The multiplayer chunk (kind 8) in full: every field `RTSPhysics::Restore` (005531fc) and
//! `EEPhysics::Restore` (0054664b) read, named by the offset it lands at, and the eight
//! communications words; and the chunk written as `EEPMultiplayerHelper::Save` (0053ead5)
//! writes it: `EEPhysics::Save` (0054744b, which begins with `RTSPhysics::Save` 00553593), then
//! the eight words. `crate::physics` reads the fields the port uses; this module keeps every
//! one, so a chunk the original wrote is written again byte for byte
//! (`notes/saved-games-format.md` 3).

use crate::{Cursor, Error, index, writer::Writer};

/// `RTSPhysics`'s saved fields, in file order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RtsPhysics {
    /// `+0x18`, the synchronized generator's state.
    pub random_state: u32,
    /// `+0x28`.
    pub word_28: u32,
    /// `+0x2c`, which `Save` writes and `Restore` reads into a local and drops; the restored
    /// physics keeps its own byte, and starts its timer again when that byte is set.
    pub byte_2c: u8,
    /// `+0x50`, seconds per tick.
    pub seconds_per_tick: f32,
    /// `+0x54`, the timer interval in milliseconds.
    pub interval_milliseconds: u32,
    /// `+0x58`, ticks per real second.
    pub rate: u32,
    /// `+0x5c`, ticks run.
    pub ticks_run: u32,
    /// `+0x64`.
    pub word_64: u32,
    /// `+0x68` and `+0x69`.
    pub bytes_68: [u8; 2],
}

/// `EEPhysics`'s own saved fields, in file order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EePhysics {
    /// `+0x80`, the current physics tick.
    pub physics_tick: u32,
    /// `+0x84`, `+0x88` (ticks per game second), `+0x8c` (game seconds per tick), `+0x90`.
    pub floats_84: [f32; 4],
    /// `+0x98`, game milliseconds per tick.
    pub milliseconds_per_tick: f32,
    /// `+0xa8` and `+0xac`, written as signed words.
    pub times: [u32; 2],
    /// `+0xb4..+0xc8`.
    pub counters: [u32; 6],
    /// `+0x94`, the game clock in milliseconds.
    pub game_milliseconds: f32,
    /// `+0xd8`, `+0xdc`.
    pub words_d8: [u32; 2],
    /// `+0xe0`.
    pub byte_e0: u8,
    /// `+0x9c`.
    pub float_9c: f32,
    /// `+0xe3`, `+0xe4`, `+0xe5`.
    pub bytes_e3: [u8; 3],
    /// `+0xe6`, which the restore reads only from format 0.0xcf on; `Save` always writes it.
    pub byte_e6: Option<u8>,
}

/// The whole chunk.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fields {
    pub rts: RtsPhysics,
    pub ee: EePhysics,
    /// The eight words `EEPMultiplayerHelper::Save` gathers from the communications layer, in
    /// file order: a word from `PTR_00823b88` (a server), a client's slot 2 and its `+0xbc`,
    /// the layer's `+0x10` and `+4`, then a server's `+0x1a0`, slot 2 and `+0x178`; a field
    /// the other side's object lacks is 0.
    pub communications: [u32; 8],
}

/// Reads a whole unpacked multiplayer chunk of version `(major, minor)` field by field; it
/// must end at its last byte.
pub fn read(chunk: &[u8], (major, minor): (u32, u32)) -> Result<Fields, Error> {
    let mut cursor = Cursor { bytes: chunk, offset: 0 };
    let rts = RtsPhysics {
        random_state: cursor.u32()?,
        word_28: cursor.u32()?,
        byte_2c: cursor.u8()?,
        seconds_per_tick: cursor.f32()?,
        interval_milliseconds: cursor.u32()?,
        rate: cursor.u32()?,
        ticks_run: cursor.u32()?,
        word_64: cursor.u32()?,
        bytes_68: [cursor.u8()?, cursor.u8()?],
    };
    assert_eq!(cursor.offset, 31, "RTSPhysics::Restore's fields");
    let ee = ee_physics(&mut cursor, major != 0 || minor >= 0xcf)?;
    let mut communications = [0u32; 8];
    for word in &mut communications {
        *word = cursor.u32()?;
    }
    if !cursor.at_end() {
        return Err(Error::Malformed);
    }
    assert_eq!(index(cursor.offset), chunk.len(), "the whole chunk read");
    assert!(ee.byte_e6.is_some() || major == 0 && minor < 0xcf, "the last byte from 0.0xcf");
    Ok(Fields { rts, ee, communications })
}

fn ee_physics(cursor: &mut Cursor<'_>, last_byte: bool) -> Result<EePhysics, Error> {
    let before = cursor.offset;
    let physics_tick = cursor.u32()?;
    let floats_84 = [cursor.f32()?, cursor.f32()?, cursor.f32()?, cursor.f32()?];
    let milliseconds_per_tick = cursor.f32()?;
    let times = [cursor.u32()?, cursor.u32()?];
    let mut counters = [0u32; 6];
    for counter in &mut counters {
        *counter = cursor.u32()?;
    }
    let game_milliseconds = cursor.f32()?;
    assert_eq!(cursor.offset, crate::physics::GAME_CLOCK_AT + 4, "the clock where it is");
    let words_d8 = [cursor.u32()?, cursor.u32()?];
    let byte_e0 = cursor.u8()?;
    let float_9c = cursor.f32()?;
    let bytes_e3 = [cursor.u8()?, cursor.u8()?, cursor.u8()?];
    let byte_e6 = if last_byte { Some(cursor.u8()?) } else { None };
    assert_eq!(cursor.offset - before, 76 + u32::from(last_byte), "EEPhysics's fields");
    Ok(EePhysics {
        physics_tick,
        floats_84,
        milliseconds_per_tick,
        times,
        counters,
        game_milliseconds,
        words_d8,
        byte_e0,
        float_9c,
        bytes_e3,
        byte_e6,
    })
}

/// Writes the chunk as `EEPMultiplayerHelper::Save` (0053ead5) does for a current format:
/// `RTSPhysics::Save`, `EEPhysics::Save`, then the eight words. The last physics byte is
/// written when the fields have it (every format from 0.0xcf). Returns the bytes written.
pub fn write(fields: &Fields, out: &mut [u8]) -> Result<u32, Error> {
    let mut writer = Writer::new(out);
    let rts = &fields.rts;
    writer.u32(rts.random_state)?;
    writer.u32(rts.word_28)?;
    writer.u8(rts.byte_2c)?;
    writer.f32(rts.seconds_per_tick)?;
    for word in [rts.interval_milliseconds, rts.rate, rts.ticks_run, rts.word_64] {
        writer.u32(word)?;
    }
    writer.put(&rts.bytes_68)?;
    assert_eq!(writer.at, 31, "RTSPhysics::Save's fields");
    let ee = &fields.ee;
    writer.u32(ee.physics_tick)?;
    for value in ee.floats_84 {
        writer.f32(value)?;
    }
    writer.f32(ee.milliseconds_per_tick)?;
    for word in ee.times.into_iter().chain(ee.counters) {
        writer.u32(word)?;
    }
    writer.f32(ee.game_milliseconds)?;
    writer.u32(ee.words_d8[0])?;
    writer.u32(ee.words_d8[1])?;
    writer.u8(ee.byte_e0)?;
    writer.f32(ee.float_9c)?;
    writer.put(&ee.bytes_e3)?;
    if let Some(byte) = ee.byte_e6 {
        writer.u8(byte)?;
    }
    for word in fields.communications {
        writer.u32(word)?;
    }
    assert!(writer.at == 31 + 76 + 32 || writer.at == 31 + 77 + 32, "the chunk's two sizes");
    assert!(index(writer.at) <= writer.bytes.len(), "inside the buffer");
    Ok(writer.at)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every field is read where the restores put it and agrees with `crate::physics`; the
    /// chunk is written back byte for byte, with and without the last physics byte.
    #[test]
    fn the_multiplayer_chunk_reads_and_writes_back() {
        let mut bytes = [0u8; 140];
        for (at, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::try_from(at % 251).unwrap();
        }
        let fields = read(&bytes, (0, 231)).unwrap();
        let used = crate::physics::read(&bytes, (0, 231)).unwrap();
        assert_eq!(fields.rts.random_state, used.random_state);
        assert_eq!((fields.rts.rate, fields.ee.physics_tick), (used.rate, used.physics_tick));
        assert_eq!(fields.ee.floats_84[1].to_bits(), used.ticks_per_game_second.to_bits());
        assert_eq!(fields.ee.game_milliseconds.to_bits(), used.game_milliseconds.to_bits());
        assert_eq!(fields.communications, used.communications);
        assert_eq!(fields.rts.byte_2c, 8, "the byte after two words");
        let mut out = [0u8; 140];
        assert_eq!(write(&fields, &mut out), Ok(140));
        assert_eq!(out, bytes);
        let older = read(&bytes[..139], (0, 0xce)).unwrap();
        assert_eq!(older.ee.byte_e6, None);
        assert_eq!(write(&older, &mut out), Ok(139));
        assert_eq!(out[..139], bytes[..139]);
        assert_eq!(write(&fields, &mut out[..139]), Err(Error::OutputSmall));
        assert_eq!(read(&bytes[..139], (0, 231)), Err(Error::Truncated));
    }
}
