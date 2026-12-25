//! The original game's datagram layer, as `TCP Protocol.dll` speaks it
//! (`notes/network_transport.md` 2 and 3): every UDP datagram is a key byte in the clear and
//! the RC4 encryption of the rest, and LAN games are found by a broadcast query and a reply.
//!
//! This is the first piece of speaking to the original on the network; the messages inside the
//! datagrams (`notes/network_messages.md`) are not encoded here yet.

/// The port game datagrams and discovery share (`notes/network_transport.md` 1).
pub const GAME_PORT: u16 = 33334;
/// The port of the file-transfer stream, whose bytes are not encrypted.
pub const TRANSFER_PORT: u16 = 33335;
/// The bytes of the key table the cipher keys are cut from.
pub const KEY_TABLE_BYTES: u32 = 261;
/// The bytes of one cipher key.
pub const KEY_BYTES: u32 = 7;
/// The key bytes a sender may choose: 1 to 254 (0 would leave a datagram in the clear).
pub const KEY_BYTE_MAX: u8 = 254;
/// A discovery query's type byte and length.
pub const QUERY_TYPE: u8 = 0x15;
pub const QUERY_BYTES: u32 = 67;
/// A discovery reply's type byte and length.
pub const REPLY_TYPE: u8 = 0x16;
pub const REPLY_BYTES: u32 = 136;
/// The service name field's width (NUL included), and the session name's.
pub const SERVICE_BYTES: u32 = 65;
pub const SESSION_BYTES: u32 = 69;
/// The service name the original searches for and answers to.
pub const SERVICE: &[u8] = b"EEService";

const _: () = assert!(KEY_BYTE_MAX as u32 + KEY_BYTES - 1 <= KEY_TABLE_BYTES, "keys in the table");
const _: () = assert!(2 + SERVICE_BYTES == QUERY_BYTES, "a query is its type and service");
const _: () = assert!(2 + SERVICE_BYTES + SESSION_BYTES == REPLY_BYTES, "and a reply adds a name");

pub type KeyTable = [u8; KEY_TABLE_BYTES as usize];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not the length a discovery packet has.
    Length,
    /// Not the type byte expected.
    Kind,
    /// A name without its NUL within its field, or one too long to send.
    Name,
}

/// The key table, the same on every machine: 261 draws of the engine's `URandom` seeded with
/// `0xffffffff`, each the `f32` draw times 255 truncated toward zero (`NPIMActivate`). The
/// product of an `f32` and 255 is exact in `f64`, as in the original's x87 multiply.
pub fn key_table() -> KeyTable {
    let mut random = random_map::random::Random::new(u32::MAX);
    let mut table = [0u8; KEY_TABLE_BYTES as usize];
    for byte in &mut table {
        let scaled = f64::from(random.generate()) * 255.0;
        assert!((0.0..=255.0).contains(&scaled), "a draw in [0, 1] times 255");
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0..=255")]
        let truncated = scaled as u8;
        *byte = truncated;
    }
    assert_eq!(table.len(), KEY_TABLE_BYTES as usize);
    assert!(table.iter().any(|b| *b != table[0]), "a table of draws, not a constant");
    table
}

/// RC4 (key schedule and stream) over `data` in place with `key`: the cipher restarts for every
/// datagram, so this is one whole run.
fn rc4(key: &[u8], data: &mut [u8]) {
    assert!(!key.is_empty(), "a key");
    assert!(key.len() <= 256, "a key RC4 can schedule");
    let mut state = [0u8; 256];
    for (slot, value) in state.iter_mut().zip(0u8..=255) {
        *slot = value;
    }
    let mut j = 0u8;
    for i in 0..256 {
        j = j.wrapping_add(state[i]).wrapping_add(key[i % key.len()]);
        state.swap(i, usize::from(j));
    }
    let sum: u32 = state.iter().map(|b| u32::from(*b)).sum();
    assert_eq!(sum, 255 * 256 / 2, "the schedule leaves a permutation");
    let (mut i, mut j) = (0u8, 0u8);
    for byte in data.iter_mut() {
        i = i.wrapping_add(1);
        j = j.wrapping_add(state[usize::from(i)]);
        state.swap(usize::from(i), usize::from(j));
        let sum = state[usize::from(i)].wrapping_add(state[usize::from(j)]);
        *byte ^= state[usize::from(sum)];
    }
}

/// Encrypts or decrypts a datagram in place by its key byte (byte 0): RC4 under the seven table
/// bytes from `key − 1`, over bytes 1 onward. Key byte 0 leaves it as it is, as the receiver
/// does (`NPIMReceive`). RC4 is its own inverse, so this both seals and opens.
pub fn crypt(table: &KeyTable, datagram: &mut [u8]) {
    let length = datagram.len();
    let Some((&mut key_byte, rest)) = datagram.split_first_mut() else { return };
    if key_byte == 0 {
        return;
    }
    let first = u32::from(key_byte) - 1;
    let last = (first + KEY_BYTES).min(KEY_TABLE_BYTES);
    assert!(first < KEY_TABLE_BYTES, "a key byte within the table");
    assert_eq!(rest.len() + 1, length, "everything after the key byte is encrypted");
    assert!(last - first == KEY_BYTES || key_byte > KEY_BYTE_MAX, "a whole key for 1..=254");
    rc4(&table[crate::index(first)..crate::index(last)], rest);
}

/// Seals a datagram for sending: `key_byte` (1 to 254, any the sender likes) over byte 0, then
/// the rest encrypted.
pub fn seal(table: &KeyTable, key_byte: u8, datagram: &mut [u8]) {
    assert!((1..=KEY_BYTE_MAX).contains(&key_byte), "a key byte the original sends");
    assert!(!datagram.is_empty(), "a datagram has its key byte");
    datagram[0] = key_byte;
    crypt(table, datagram);
    assert_eq!(datagram[0], key_byte, "the key byte stays in the clear");
}

/// Writes `name` NUL-terminated into `field`, zeros after it; a name that leaves no room for
/// its NUL, or that holds one, is refused.
fn put_name(field: &mut [u8], name: &[u8]) -> Result<(), Error> {
    if name.len() >= field.len() || name.contains(&0) {
        return Err(Error::Name);
    }
    field.fill(0);
    field[..name.len()].copy_from_slice(name);
    assert_eq!(&field[..name.len()], name, "the name copied");
    assert_eq!(field[name.len()], 0, "terminated");
    assert!(field.len() > name.len(), "room for the NUL");
    Ok(())
}

/// The name in a field: the bytes before its NUL, which must fall inside the field.
fn name_in(field: &[u8]) -> Result<&[u8], Error> {
    let end = field.iter().position(|b| *b == 0).ok_or(Error::Name)?;
    assert!(end < field.len(), "the NUL inside the field");
    assert!(field.len() <= SESSION_BYTES as usize, "no field is wider than the session's");
    assert!(!field[..end].contains(&0), "the first NUL");
    Ok(&field[..end])
}

/// A discovery query for `service`, decrypted (byte 0 is left for [`seal`]).
pub fn query(service: &[u8]) -> Result<[u8; QUERY_BYTES as usize], Error> {
    let mut packet = [0u8; QUERY_BYTES as usize];
    packet[1] = QUERY_TYPE;
    put_name(&mut packet[2..], service)?;
    assert_eq!(packet[1], QUERY_TYPE);
    assert_eq!(packet[0], 0, "the key byte is left for sealing");
    assert_eq!(packet.len(), QUERY_BYTES as usize);
    Ok(packet)
}

/// The service a decrypted query asks for.
pub fn read_query(packet: &[u8]) -> Result<&[u8], Error> {
    if packet.len() != QUERY_BYTES as usize {
        return Err(Error::Length);
    }
    if packet[1] != QUERY_TYPE {
        return Err(Error::Kind);
    }
    let service = name_in(&packet[2..])?;
    assert!(service.len() < SERVICE_BYTES as usize, "within its field");
    assert_eq!(packet[1], QUERY_TYPE, "a query");
    assert_eq!(packet.len(), QUERY_BYTES as usize);
    Ok(service)
}

/// A host's reply naming its `service` and `session` (the game's name), decrypted.
pub fn reply(service: &[u8], session: &[u8]) -> Result<[u8; REPLY_BYTES as usize], Error> {
    let mut packet = [0u8; REPLY_BYTES as usize];
    packet[1] = REPLY_TYPE;
    let (service_field, session_field) = packet[2..].split_at_mut(SERVICE_BYTES as usize);
    put_name(service_field, service)?;
    put_name(session_field, session)?;
    assert_eq!(session_field.len(), SESSION_BYTES as usize);
    assert_eq!(packet[1], REPLY_TYPE);
    assert_eq!(packet[0], 0, "the key byte is left for sealing");
    Ok(packet)
}

/// The service and session a decrypted reply names. The searcher counts a datagram only when
/// it is exactly a reply's length with the reply's type.
pub fn read_reply(packet: &[u8]) -> Result<(&[u8], &[u8]), Error> {
    if packet.len() != REPLY_BYTES as usize {
        return Err(Error::Length);
    }
    if packet[1] != REPLY_TYPE {
        return Err(Error::Kind);
    }
    let (service_field, session_field) = packet[2..].split_at(SERVICE_BYTES as usize);
    let names = (name_in(service_field)?, name_in(session_field)?);
    assert!(names.0.len() < SERVICE_BYTES as usize);
    assert!(names.1.len() < SESSION_BYTES as usize);
    assert_eq!(packet[1], REPLY_TYPE, "a reply");
    Ok(names)
}

/// The WON LAN lobby's broadcast port and the lobby port its announcements name, as
/// `WONLobby.cfg` sets them (`notes/network_transport.md` 3a).
pub const LAN_BROADCAST_PORT: u16 = 8585;
pub const LOBBY_PORT: u16 = 33336;
/// A LAN host's announcement: its type byte and length.
pub const ANNOUNCEMENT_TYPE: u8 = 2;
pub const ANNOUNCEMENT_BYTES: u32 = 3;

/// The lobby port a LAN host's announcement names: a type byte 2 and a little-endian `u16`,
/// sent in the clear every 15 s to the broadcast address's port 8585.
pub fn read_announcement(datagram: &[u8]) -> Result<u16, Error> {
    if datagram.len() != ANNOUNCEMENT_BYTES as usize {
        return Err(Error::Length);
    }
    if datagram[0] != ANNOUNCEMENT_TYPE {
        return Err(Error::Kind);
    }
    let port = u16::from_le_bytes([datagram[1], datagram[2]]);
    assert_eq!(datagram.len(), 3, "a type and a port");
    assert_eq!(datagram[0], ANNOUNCEMENT_TYPE, "an announcement");
    assert_eq!(port.to_le_bytes(), [datagram[1], datagram[2]], "the port as sent");
    Ok(port)
}

/// A LAN host's announcement for `port`.
pub fn announcement(port: u16) -> [u8; ANNOUNCEMENT_BYTES as usize] {
    let [low, high] = port.to_le_bytes();
    let datagram = [ANNOUNCEMENT_TYPE, low, high];
    assert_eq!(read_announcement(&datagram), Ok(port), "reads back");
    assert_eq!(datagram[0], ANNOUNCEMENT_TYPE);
    assert_eq!(datagram.len(), ANNOUNCEMENT_BYTES as usize, "three bytes");
    datagram
}

/// The WON lobby's other broadcast types (`notes/network_transport.md` 3b): a game in full (the
/// port and the summary), the game gone, and a browser asking who is hosting.
pub const BROADCAST_GAME_TYPE: u8 = 1;
pub const BROADCAST_GONE_TYPE: u8 = 3;
pub const BROADCAST_SOLICIT_TYPE: u8 = 4;
/// The most a broadcast or ping datagram can hold: the lobby receives into 1024 bytes.
pub const LOBBY_DATAGRAM_BYTES_MAX: u32 = 1024;
/// A ping query's type and length, and its reply's type.
pub const PING_TYPE: u8 = 7;
pub const PING_BYTES: u32 = 5;
pub const PING_REPLY_TYPE: u8 = 8;
/// Ping flags: send the summary, send the details (16 options and the player names).
pub const PING_SUMMARY: u8 = 1;
pub const PING_DETAILS: u8 = 2;
/// The game type of a LAN game, which a ping names and a host must match.
pub const LAN_GAME_TYPE: u8 = 1;
/// The summary's fixed bytes around the name: version, in progress, the name's count, the
/// 0..=4 value, the flags, two counts and three option bytes.
const SUMMARY_FIXED_BYTES: u32 = 2 + 1 + 2 + 1 + 1 + 2 + 2 + 3;

const _: () = assert!(PING_BYTES == 1 + 2 + 1 + 1, "type, id, game type, flags");
const _: () = assert!(SUMMARY_FIXED_BYTES + 3 < LOBBY_DATAGRAM_BYTES_MAX, "a summary fits");

/// A LAN game's summary, as a type 1 broadcast and a ping reply carry it. The name is the
/// UTF-16 little-endian bytes as sent (an even count).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Summary<'a> {
    pub version: u16,
    pub in_progress: bool,
    pub name: &'a [u8],
    /// A value the original clamps to 0..=4; its meaning is not read yet.
    pub level: u8,
    /// Bit 0 likely a password; bits 1 and 2 not read yet.
    pub flags: u8,
    pub counts: [u16; 2],
    /// Empire Earth's options 4, 0 and 2.
    pub options: [u8; 3],
}

/// A WON lobby broadcast on the LAN broadcast port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Broadcast<'a> {
    Game { port: u16, summary: Summary<'a> },
    Alive { port: u16 },
    Gone { port: u16 },
    Solicit,
}

/// A ping reply: the echoed id, the flags it answers, the summary if asked for, and the
/// details as the bytes that follow (their option widths are set at run time, not read yet).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PingReply<'a> {
    pub id: u16,
    pub flags: u8,
    pub summary: Option<Summary<'a>>,
    pub details: &'a [u8],
}

/// Reads little-endian fields in order; a read past the end is an `Error::Length`.
struct Reader<'a> {
    bytes: &'a [u8],
    at: u32,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: u32) -> Result<&'a [u8], Error> {
        assert!(self.at as usize <= self.bytes.len(), "the cursor inside the bytes");
        let end = self.at.checked_add(count).ok_or(Error::Length)?;
        if end as usize > self.bytes.len() {
            return Err(Error::Length);
        }
        let taken = &self.bytes[crate::index(self.at)..crate::index(end)];
        self.at = end;
        assert_eq!(taken.len(), count as usize, "as many as asked");
        Ok(taken)
    }

    fn byte(&mut self) -> Result<u8, Error> {
        let taken = self.take(1)?;
        assert_eq!(taken.len(), 1);
        assert!(self.at >= 1, "past the byte read");
        Ok(taken[0])
    }

    fn word(&mut self) -> Result<u16, Error> {
        let taken = self.take(2)?;
        assert_eq!(taken.len(), 2);
        assert!(self.at >= 2, "past the word read");
        Ok(u16::from_le_bytes([taken[0], taken[1]]))
    }

    fn rest(&mut self) -> &'a [u8] {
        assert!(self.at as usize <= self.bytes.len(), "the cursor inside the bytes");
        let start = self.at;
        let rest = &self.bytes[crate::index(start)..];
        self.at = u32::try_from(self.bytes.len()).expect("bounded by the datagram limit");
        assert_eq!(start as usize + rest.len(), self.bytes.len(), "the rest is the tail");
        rest
    }
}

/// Writes fields in order into a caller's buffer; running out is an `Error::Length`.
struct Writer<'a> {
    bytes: &'a mut [u8],
    at: u32,
}

impl Writer<'_> {
    fn put(&mut self, data: &[u8]) -> Result<(), Error> {
        assert!(self.at as usize <= self.bytes.len(), "the cursor inside the buffer");
        let count = u32::try_from(data.len()).map_err(|_| Error::Length)?;
        let end = self.at.checked_add(count).ok_or(Error::Length)?;
        if end as usize > self.bytes.len() {
            return Err(Error::Length);
        }
        let start = self.at;
        self.bytes[crate::index(start)..crate::index(end)].copy_from_slice(data);
        self.at = end;
        assert!(self.at as usize <= self.bytes.len());
        assert_eq!(&self.bytes[crate::index(start)..crate::index(end)], data, "copied");
        Ok(())
    }
}

fn read_summary<'a>(reader: &mut Reader<'a>) -> Result<Summary<'a>, Error> {
    let version = reader.word()?;
    let in_progress = reader.byte()? != 0;
    let units = reader.word()?;
    let name = reader.take(u32::from(units) * 2)?;
    let level = reader.byte()?;
    let flags = reader.byte()?;
    let counts = [reader.word()?, reader.word()?];
    let options = [reader.byte()?, reader.byte()?, reader.byte()?];
    assert_eq!(name.len(), usize::from(units) * 2, "two bytes a unit");
    assert!(reader.at >= SUMMARY_FIXED_BYTES, "every fixed field read");
    assert!(reader.at as usize <= reader.bytes.len(), "inside the datagram");
    Ok(Summary { version, in_progress, name, level, flags, counts, options })
}

fn write_summary(writer: &mut Writer<'_>, summary: &Summary<'_>) -> Result<(), Error> {
    if summary.name.len() % 2 != 0 {
        return Err(Error::Name);
    }
    let units = u16::try_from(summary.name.len() / 2).map_err(|_| Error::Name)?;
    let start = writer.at;
    writer.put(&summary.version.to_le_bytes())?;
    writer.put(&[u8::from(summary.in_progress)])?;
    writer.put(&units.to_le_bytes())?;
    writer.put(summary.name)?;
    writer.put(&[summary.level, summary.flags])?;
    writer.put(&summary.counts[0].to_le_bytes())?;
    writer.put(&summary.counts[1].to_le_bytes())?;
    writer.put(&summary.options)?;
    assert_eq!(writer.at - start, SUMMARY_FIXED_BYTES + u32::from(units) * 2, "all of it");
    assert!(writer.at as usize <= writer.bytes.len());
    Ok(())
}

/// Reads a WON lobby broadcast. A game's may go on after its fields: the original reads what it
/// knows and leaves the rest (007cfe30, 007923e0 test no length), and dreXmod hooks both the
/// writer and the reader of the summary (007922b0, 007923e0) for a text of its own behind it. A
/// NeoEE host's LAN answer captured on 2026-12-21 had none. The other types have exactly their
/// fields, and a datagram longer than the lobby receives is refused.
pub fn read_broadcast(datagram: &[u8]) -> Result<Broadcast<'_>, Error> {
    if datagram.is_empty() || datagram.len() > LOBBY_DATAGRAM_BYTES_MAX as usize {
        return Err(Error::Length);
    }
    let mut reader = Reader { bytes: datagram, at: 0 };
    let broadcast = match reader.byte()? {
        BROADCAST_GAME_TYPE => {
            let port = reader.word()?;
            Broadcast::Game { port, summary: read_summary(&mut reader)? }
        }
        ANNOUNCEMENT_TYPE => Broadcast::Alive { port: reader.word()? },
        BROADCAST_GONE_TYPE => Broadcast::Gone { port: reader.word()? },
        BROADCAST_SOLICIT_TYPE => Broadcast::Solicit,
        _ => return Err(Error::Kind),
    };
    let game = matches!(broadcast, Broadcast::Game { .. });
    if reader.at as usize != datagram.len() && !game {
        return Err(Error::Length);
    }
    assert!(reader.at >= 1, "the type read");
    assert!((BROADCAST_GAME_TYPE..=BROADCAST_SOLICIT_TYPE).contains(&datagram[0]), "known");
    assert_eq!(matches!(broadcast, Broadcast::Solicit), datagram.len() == 1, "only 4 is bare");
    Ok(broadcast)
}

/// Writes `broadcast` into `buffer`, returning its length.
pub fn write_broadcast(broadcast: &Broadcast<'_>, buffer: &mut [u8]) -> Result<u32, Error> {
    let limit = buffer.len().min(LOBBY_DATAGRAM_BYTES_MAX as usize);
    let mut writer = Writer { bytes: &mut buffer[..limit], at: 0 };
    match broadcast {
        Broadcast::Game { port, summary } => {
            writer.put(&[BROADCAST_GAME_TYPE])?;
            writer.put(&port.to_le_bytes())?;
            write_summary(&mut writer, summary)?;
        }
        Broadcast::Alive { port } => writer.put(&announcement(*port))?,
        Broadcast::Gone { port } => {
            writer.put(&[BROADCAST_GONE_TYPE])?;
            writer.put(&port.to_le_bytes())?;
        }
        Broadcast::Solicit => writer.put(&[BROADCAST_SOLICIT_TYPE])?,
    }
    let length = writer.at;
    assert!(length >= 1, "at least the type");
    assert!(length <= LOBBY_DATAGRAM_BYTES_MAX, "within what the lobby receives");
    assert!((BROADCAST_GAME_TYPE..=BROADCAST_SOLICIT_TYPE).contains(&buffer[0]), "a known type");
    Ok(length)
}

/// A ping query to a host's lobby port: `id`, the game type, and what to send back.
pub fn ping(id: u16, game_type: u8, flags: u8) -> [u8; PING_BYTES as usize] {
    assert_eq!(flags & !(PING_SUMMARY | PING_DETAILS), 0, "only the flags the host reads");
    let [low, high] = id.to_le_bytes();
    let datagram = [PING_TYPE, low, high, game_type, flags];
    assert_eq!(read_ping(&datagram), Ok((id, game_type, flags)), "reads back");
    datagram
}

/// The id, game type and flags of a ping query.
pub fn read_ping(datagram: &[u8]) -> Result<(u16, u8, u8), Error> {
    if datagram.len() != PING_BYTES as usize {
        return Err(Error::Length);
    }
    if datagram[0] != PING_TYPE {
        return Err(Error::Kind);
    }
    let id = u16::from_le_bytes([datagram[1], datagram[2]]);
    assert_eq!(datagram.len(), 5);
    assert_eq!(datagram[0], PING_TYPE, "a ping");
    assert_eq!(id.to_le_bytes(), [datagram[1], datagram[2]], "the id as sent");
    Ok((id, datagram[3], datagram[4]))
}

/// Writes a ping reply into `buffer`, returning its length. The host masks the flags to the two
/// it knows; the summary must be present exactly when bit 0 is set, the details are appended
/// as given and must be empty unless bit 1 is set.
pub fn write_ping_reply(reply: &PingReply<'_>, buffer: &mut [u8]) -> Result<u32, Error> {
    let flags = reply.flags & (PING_SUMMARY | PING_DETAILS);
    if (flags & PING_SUMMARY != 0) != reply.summary.is_some() {
        return Err(Error::Kind);
    }
    if flags & PING_DETAILS == 0 && !reply.details.is_empty() {
        return Err(Error::Kind);
    }
    let limit = buffer.len().min(LOBBY_DATAGRAM_BYTES_MAX as usize);
    let mut writer = Writer { bytes: &mut buffer[..limit], at: 0 };
    writer.put(&[PING_REPLY_TYPE])?;
    writer.put(&reply.id.to_le_bytes())?;
    writer.put(&[flags])?;
    if let Some(summary) = &reply.summary {
        write_summary(&mut writer, summary)?;
    }
    writer.put(reply.details)?;
    assert!(writer.at >= 4, "type, id and flags");
    assert!(writer.at <= LOBBY_DATAGRAM_BYTES_MAX);
    assert_eq!(writer.bytes[0], PING_REPLY_TYPE, "a reply");
    assert_eq!(writer.bytes[3], flags, "the masked flags");
    Ok(writer.at)
}

/// Reads a ping reply: the summary when bit 0 is set, then everything left as the details when
/// bit 1 is; bytes left over without bit 1 are refused.
pub fn read_ping_reply(datagram: &[u8]) -> Result<PingReply<'_>, Error> {
    if datagram.len() > LOBBY_DATAGRAM_BYTES_MAX as usize {
        return Err(Error::Length);
    }
    let mut reader = Reader { bytes: datagram, at: 0 };
    if reader.byte()? != PING_REPLY_TYPE {
        return Err(Error::Kind);
    }
    let id = reader.word()?;
    let flags = reader.byte()?;
    if flags & !(PING_SUMMARY | PING_DETAILS) != 0 {
        return Err(Error::Kind);
    }
    let summary = if flags & PING_SUMMARY == 0 { None } else { Some(read_summary(&mut reader)?) };
    let details = reader.rest();
    if flags & PING_DETAILS == 0 && !details.is_empty() {
        return Err(Error::Length);
    }
    assert_eq!(reader.at as usize, datagram.len(), "all of it read");
    assert!(summary.is_some() == (flags & PING_SUMMARY != 0));
    assert!(details.is_empty() || flags & PING_DETAILS != 0, "details only when asked");
    Ok(PingReply { id, flags, summary, details })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The key table matches an independent computation of the generator (its first twelve and
    /// last four bytes, and its sum), and every byte is a truncated draw, so at most 254.
    #[test]
    fn the_key_table_is_the_generators() {
        let table = key_table();
        assert_eq!(table[..12], [0, 231, 26, 86, 243, 61, 40, 19, 207, 31, 46, 218]);
        assert_eq!(table[257..], [181, 135, 43, 63]);
        assert_eq!(table.iter().map(|b| u32::from(*b)).sum::<u32>(), 34_946);
        assert!(table.iter().all(|b| *b <= 254), "255 times a draw below 1");
    }

    /// RC4 gives the published test vector (key "Key", plaintext "Plaintext"), and a sealed
    /// datagram matches an independent computation and opens back to what was sealed.
    #[test]
    fn datagrams_seal_and_open() {
        let mut data = *b"Plaintext";
        rc4(b"Key", &mut data);
        assert_eq!(data, [0xbb, 0xf3, 0x16, 0xe8, 0xd9, 0x40, 0xaf, 0x0a, 0xd3]);
        let table = key_table();
        let mut datagram = [0u8, 0x22, 1, 2, 3];
        seal(&table, 7, &mut datagram);
        assert_eq!(datagram, [7, 0x6e, 0x4b, 0x4b, 0xe9], "key byte clear, the rest RC4");
        crypt(&table, &mut datagram);
        assert_eq!(datagram, [7, 0x22, 1, 2, 3], "opened");
        let mut clear = [0u8, 9, 9];
        crypt(&table, &mut clear);
        assert_eq!(clear, [0, 9, 9], "key byte 0 is left in the clear");
    }

    /// Discovery packets have the original's lengths and types and carry their names; packets
    /// of the wrong length, type or with an unterminated name are refused.
    #[test]
    fn discovery_packets_round_trip() {
        let packet = query(SERVICE).unwrap();
        assert_eq!(read_query(&packet), Ok(SERVICE));
        let answer = reply(SERVICE, b"Tyler's game").unwrap();
        assert_eq!(read_reply(&answer), Ok((SERVICE, b"Tyler's game".as_slice())));
        assert_eq!(read_reply(&packet), Err(Error::Length), "a query is not a reply");
        let mut wrong = answer;
        wrong[1] = QUERY_TYPE;
        assert_eq!(read_reply(&wrong), Err(Error::Kind));
        let mut unterminated = packet;
        unterminated[2..].fill(b'x');
        assert_eq!(read_query(&unterminated), Err(Error::Name));
        assert_eq!(query(&[b'x'; 65]), Err(Error::Name), "no room for the NUL");
        assert_eq!(reply(SERVICE, &[b'y'; 69]), Err(Error::Name));
    }

    /// The announcement the original was captured broadcasting while hosting a LAN game
    /// (`02 38 82`) names the lobby port 33336; other lengths and types are refused.
    #[test]
    fn the_captured_lan_announcement_names_the_lobby_port() {
        assert_eq!(read_announcement(&[0x02, 0x38, 0x82]), Ok(LOBBY_PORT));
        assert_eq!(announcement(LOBBY_PORT), [0x02, 0x38, 0x82]);
        assert_eq!(read_announcement(&[0x02, 0x38]), Err(Error::Length));
        assert_eq!(read_announcement(&[0x03, 0x38, 0x82]), Err(Error::Kind));
    }

    /// A summary for a game named "Ab" (UTF-16 `41 00 62 00`).
    fn summary() -> Summary<'static> {
        Summary {
            version: 0x1234,
            in_progress: false,
            name: &[0x41, 0, 0x62, 0],
            level: 2,
            flags: 1,
            counts: [3, 8],
            options: [5, 6, 7],
        }
    }

    /// The broadcasts have the layouts read from the code, byte for byte: a type 1 is the type,
    /// the port and the summary (version, in progress, the name's unit count and units, the
    /// 0..=4 value, flags, two counts, three options); 2, 3 and 4 are as short as they look. The
    /// captured `02 38 82` reads as type 2. Truncated, padded and unknown datagrams are refused.
    #[test]
    fn lobby_broadcasts_have_the_read_layouts() {
        let expected: [u8; 21] =
            [1, 0x38, 0x82, 0x34, 0x12, 0, 2, 0, 0x41, 0, 0x62, 0, 2, 1, 3, 0, 8, 0, 5, 6, 7];
        let game = Broadcast::Game { port: LOBBY_PORT, summary: summary() };
        let mut buffer = [0u8; 64];
        let length = write_broadcast(&game, &mut buffer).unwrap();
        assert_eq!(&buffer[..length as usize], expected);
        assert_eq!(read_broadcast(&expected), Ok(game));
        assert_eq!(read_broadcast(&[2, 0x38, 0x82]), Ok(Broadcast::Alive { port: LOBBY_PORT }));
        assert_eq!(read_broadcast(&[3, 0x38, 0x82]), Ok(Broadcast::Gone { port: LOBBY_PORT }));
        assert_eq!(read_broadcast(&[4]), Ok(Broadcast::Solicit));
        for broadcast in [Broadcast::Gone { port: 9 }, Broadcast::Solicit] {
            let length = write_broadcast(&broadcast, &mut buffer).unwrap();
            assert_eq!(read_broadcast(&buffer[..length as usize]), Ok(broadcast));
        }
        assert_eq!(read_broadcast(&expected[..20]), Err(Error::Length), "truncated");
        assert_eq!(read_broadcast(&[4, 0]), Err(Error::Length), "padded");
        let mut longer = [0u8; 25];
        longer[..21].copy_from_slice(&expected);
        longer[21..].copy_from_slice(b"\x02\x00{}");
        assert_eq!(read_broadcast(&longer), Ok(game), "a mod's bytes after the game's are left");
        assert_eq!(read_broadcast(&[9]), Err(Error::Kind));
        assert_eq!(read_broadcast(&[]), Err(Error::Length));
        assert_eq!(write_broadcast(&game, &mut buffer[..20]), Err(Error::Length), "no room");
        let odd = Summary { name: &[0x41], ..summary() };
        let odd_game = Broadcast::Game { port: 1, summary: odd };
        assert_eq!(write_broadcast(&odd_game, &mut buffer), Err(Error::Name), "half a unit");
    }

    /// A ping query is `07`, the id, the game type and the flags; its reply is `08`, the id, the
    /// masked flags, the summary when bit 0 is set and the details after it when bit 1 is.
    #[test]
    fn pings_and_replies_have_the_read_layouts() {
        assert_eq!(ping(0x0102, LAN_GAME_TYPE, PING_DETAILS), [7, 2, 1, 1, 2]);
        assert_eq!(read_ping(&[7, 2, 1, 1, 2]), Ok((0x0102, 1, 2)));
        assert_eq!(read_ping(&[8, 2, 1, 1, 2]), Err(Error::Kind));
        assert_eq!(read_ping(&[7, 2, 1, 1]), Err(Error::Length));
        let reply = PingReply { id: 0x0102, flags: 3, summary: Some(summary()), details: &[9, 9] };
        let mut buffer = [0u8; 64];
        let length = write_ping_reply(&reply, &mut buffer).unwrap();
        assert_eq!(buffer[..4], [8, 2, 1, 3]);
        assert_eq!(buffer[4..6], [0x34, 0x12], "the summary follows");
        assert_eq!(buffer[length as usize - 2..length as usize], [9, 9], "then the details");
        assert_eq!(read_ping_reply(&buffer[..length as usize]), Ok(reply));
        let bare = PingReply { id: 1, flags: 0, summary: None, details: &[] };
        assert_eq!(read_ping_reply(&[8, 1, 0, 0]), Ok(bare));
        assert_eq!(read_ping_reply(&[8, 1, 0, 0, 5]), Err(Error::Length), "bytes unasked for");
        assert_eq!(read_ping_reply(&[8, 1, 0, 1]), Err(Error::Length), "a summary missing");
        assert_eq!(read_ping_reply(&[8, 1, 0, 4]), Err(Error::Kind), "an unknown flag");
        let mismatched = PingReply { flags: 1, ..bare };
        assert_eq!(write_ping_reply(&mismatched, &mut buffer), Err(Error::Kind));
    }
}
