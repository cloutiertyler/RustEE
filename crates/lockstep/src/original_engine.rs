//! The original's engine messages (`NEMessage` types 0x20..0x3c, `Low-Level Engine.dll`), as
//! they sit inside a datagram before sealing (`notes/network_transport.md` 5,
//! `notes/network_messages.md` 1): a four-byte header (byte 0 left for the cipher key, then the
//! type, the slot it is for and the slot it is from) and the body, little-endian and packed.
//!
//! The communications tick (0x26) and its response (0x27) carry whole game messages back to
//! back with no lengths; splitting them needs each game message's size, so they are kept here as
//! raw bytes with their count.

/// The for-slot that addresses everyone.
pub const EVERYONE: u8 = 0xff;
/// The originating slot of messages the host makes itself.
pub const FROM_HOST: u8 = 0xfe;
/// The header's bytes; every body follows at this offset.
pub const HEADER_BYTES: u32 = 4;
/// The longest message a host reads (`ProcessPendingPlayerInputs`, 512 bytes) and a client
/// (`NESynchronousClient::Receive`, 576).
pub const HOST_RECEIVE_BYTES_MAX: u32 = 512;
pub const CLIENT_RECEIVE_BYTES_MAX: u32 = 576;
/// The longest string text this encoder writes, so a message always fits a receive buffer.
pub const TEXT_BYTES_MAX: u32 = 240;

pub const ADD_PLAYER: u8 = 0x20;
pub const ADD_PLAYER_RESPONSE: u8 = 0x21;
pub const CONNECTION_REQUEST: u8 = 0x22;
pub const CONNECTION_RESPONSE: u8 = 0x23;
pub const DISCONNECTION: u8 = 0x24;
pub const TICK: u8 = 0x26;
pub const TICK_RESPONSE: u8 = 0x27;
pub const CONNECTION_CHECK: u8 = 0x29;
pub const CONNECTION_CHECK_RESPONSE: u8 = 0x2a;
pub const REMOVE_PLAYER: u8 = 0x2b;
pub const START_GAME: u8 = 0x2d;
pub const START_GAME_RESPONSE: u8 = 0x2e;
pub const WORLD_CHECKSUM: u8 = 0x31;
pub const WORLD_CHECKSUM_RESPONSE: u8 = 0x32;
pub const RECONNECTION_REQUEST: u8 = 0x37;
pub const RECONNECTION_RESPONSE: u8 = 0x38;
pub const SERVER_IS_ALIVE: u8 = 0x3a;

/// The body width of a fixed-size engine message (`notes/network_transport.md` 5).
const fn short_width(kind: u8) -> u32 {
    match kind {
        DISCONNECTION => 1,
        CONNECTION_CHECK
        | CONNECTION_CHECK_RESPONSE
        | REMOVE_PLAYER
        | START_GAME
        | START_GAME_RESPONSE => 4,
        WORLD_CHECKSUM => 5,
        WORLD_CHECKSUM_RESPONSE | RECONNECTION_REQUEST => 8,
        RECONNECTION_RESPONSE => 9,
        _ => 0,
    }
}

// Every fixed body fits the widest, the reconnection response's nine bytes, and an unknown kind
// has none.
const SHORT_WIDTH_MAX: u32 = 9;
const _: () = assert!(short_width(RECONNECTION_RESPONSE) == SHORT_WIDTH_MAX);
const _: () = assert!(short_width(WORLD_CHECKSUM_RESPONSE) == 8);
const _: () = assert!(short_width(WORLD_CHECKSUM) < short_width(WORLD_CHECKSUM_RESPONSE));
const _: () = assert!(short_width(SERVER_IS_ALIVE) == 0);

const _: () =
    assert!(HEADER_BYTES + 1 + 2 * (4 + TEXT_BYTES_MAX + 2) + 4 <= HOST_RECEIVE_BYTES_MAX);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Ends inside a field, or the output buffer is too small.
    Truncated,
    /// Bytes after the last field.
    Trailing,
    /// A type this module does not read.
    Kind,
    /// A string whose count is below 2, or text over [`TEXT_BYTES_MAX`] to write.
    Text,
}

/// Who a message is for and from (header bytes 2 and 3; byte 1 is its type).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Route {
    pub for_slot: u8,
    pub from_slot: u8,
}

/// An engine message's fields. Fields whose meaning the notes mark as a gap keep the original's
/// position and width under a plain name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine<'a> {
    /// 0x20: the host names a player in a slot.
    AddPlayer {
        slot: u8,
        name: &'a [u8],
    },
    /// 0x21: the answer to 0x20, with no body.
    AddPlayerResponse,
    /// 0x22: a client asks to join, with its version string and content checksum.
    ConnectionRequest {
        behind_firewall: bool,
        version: &'a [u8],
        player: &'a [u8],
        content: u32,
    },
    /// 0x23: the host's answer: the result, a byte not yet read, the client's slot, the current
    /// communications tick, and the host's version.
    ConnectionResponse {
        result: i32,
        unread: u8,
        slot: u8,
        tick: u32,
        version: &'a [u8],
    },
    /// 0x24: a client leaves.
    Disconnection {
        exiting: bool,
    },
    /// 0x26: a communications tick: its number, the physics ticks to run, a byte not yet read,
    /// whether to checksum and to dump the world, and its game messages.
    Tick {
        number: u32,
        ticks: u8,
        unread: u8,
        checksum: bool,
        dump: bool,
        count: u8,
        messages: &'a [u8],
    },
    /// 0x27: a client's answer to a tick, with its own game messages.
    TickResponse {
        first: u32,
        number: u32,
        second: u16,
        count: u8,
        messages: &'a [u8],
    },
    /// 0x29 and 0x2a: the host's time, sent and echoed.
    ConnectionCheck {
        time: u32,
    },
    ConnectionCheckResponse {
        time: u32,
    },
    /// 0x2b: a player is removed, and why.
    RemovePlayer {
        slot: u8,
        out_of_sync: bool,
        exiting: bool,
        booted: bool,
    },
    /// 0x2d and 0x2e.
    StartGame {
        value: u32,
    },
    StartGameResponse {
        value: u32,
    },
    /// 0x31: checksum the world at a tick; 0x32 the answer's two words.
    WorldChecksum {
        tick: u32,
        dump: bool,
    },
    WorldChecksumResponse {
        first: u32,
        second: u32,
    },
    /// 0x37: after the host migrates, a client asks the new host back in with its game
    /// counter and its world player index (`NEMClientReconnectionRequest(unsigned long,
    /// unsigned long)` lle:10008bba, sent by `EEAServerMigration::Execute` 0040529a).
    ReconnectionRequest {
        tick: u32,
        player: u32,
    },
    /// 0x38: the new host's answer: a result (0), the client's new slot, and the host's
    /// communications tick (`NEMClientReconnectionRequestResponse(long, unsigned char,
    /// unsigned long)` lle:10008c67; export 1004dcef writes `+0xc`, `+0x14`, `+0x10`).
    ReconnectionResponse {
        result: i32,
        slot: u8,
        tick: u32,
    },
    /// 0x3a.
    ServerIsAlive,
}

/// A cursor writing into a caller's buffer.
pub(crate) struct Writer<'a> {
    pub(crate) bytes: &'a mut [u8],
    pub(crate) at: u32,
}

impl Writer<'_> {
    pub(crate) fn put(&mut self, field: &[u8]) -> Result<(), Error> {
        let length = u32::try_from(field.len()).map_err(|_| Error::Truncated)?;
        let end = self.at.checked_add(length).ok_or(Error::Truncated)?;
        if crate::index(end) > self.bytes.len() {
            return Err(Error::Truncated);
        }
        self.bytes[crate::index(self.at)..crate::index(end)].copy_from_slice(field);
        assert!(end >= self.at, "the cursor moves forward");
        assert!(crate::index(end) <= self.bytes.len(), "within the buffer");
        self.at = end;
        Ok(())
    }

    pub(crate) fn text(&mut self, text: &[u8]) -> Result<(), Error> {
        let length = u32::try_from(text.len()).map_err(|_| Error::Text)?;
        if length > TEXT_BYTES_MAX || text.contains(&0) {
            return Err(Error::Text);
        }
        let before = self.at;
        self.put(&(length + 2).to_le_bytes())?;
        self.put(text)?;
        self.put(&[0, 0])?;
        assert!(length <= TEXT_BYTES_MAX, "a bounded text");
        assert_eq!(self.at - before, length + 6, "count, text and two zeros");
        Ok(())
    }
}

/// A cursor reading a received message.
pub(crate) struct Reader<'a> {
    pub(crate) bytes: &'a [u8],
    pub(crate) at: u32,
}

impl<'a> Reader<'a> {
    pub(crate) fn take(&mut self, count: u32) -> Result<&'a [u8], Error> {
        let end = self.at.checked_add(count).ok_or(Error::Truncated)?;
        if crate::index(end) > self.bytes.len() {
            return Err(Error::Truncated);
        }
        let field = &self.bytes[crate::index(self.at)..crate::index(end)];
        assert_eq!(field.len(), crate::index(count), "the width asked for");
        assert!(end >= self.at, "the cursor moves forward");
        self.at = end;
        Ok(field)
    }

    /// A byte; a one-byte flag is set when non-zero, since the original copies the byte.
    pub(crate) fn u8(&mut self) -> Result<u8, Error> {
        let before = self.at;
        let value = self.take(1)?[0];
        assert_eq!(self.at, before + 1, "one byte read");
        assert!(crate::index(self.at) <= self.bytes.len(), "within the datagram");
        Ok(value)
    }

    pub(crate) fn u16(&mut self) -> Result<u16, Error> {
        let before = self.at;
        let field = self.take(2)?;
        assert_eq!(self.at, before + 2, "two bytes read");
        assert!(crate::index(self.at) <= self.bytes.len(), "within the datagram");
        Ok(u16::from_le_bytes([field[0], field[1]]))
    }

    pub(crate) fn u32(&mut self) -> Result<u32, Error> {
        let before = self.at;
        let field = self.take(4)?;
        assert_eq!(self.at, before + 4, "four bytes read");
        assert!(crate::index(self.at) <= self.bytes.len(), "within the datagram");
        Ok(u32::from_le_bytes([field[0], field[1], field[2], field[3]]))
    }

    /// A string: its count (text plus two), then that many bytes; the text ends at the first
    /// NUL among them, as the original's `strlen` on the imported buffer does.
    pub(crate) fn text(&mut self) -> Result<&'a [u8], Error> {
        let count = self.u32()?;
        if count < 2 {
            return Err(Error::Text);
        }
        let stored = self.take(count)?;
        let end = stored.iter().position(|b| *b == 0).unwrap_or(stored.len());
        assert!(end <= stored.len(), "within what was stored");
        assert!(count >= 2, "a count covers the two closing zeros");
        Ok(&stored[..end])
    }

    pub(crate) fn rest(&mut self) -> &'a [u8] {
        let rest = &self.bytes[crate::index(self.at)..];
        self.at = u32::try_from(self.bytes.len()).expect("a datagram's length");
        assert_eq!(crate::index(self.at), self.bytes.len(), "read to the end");
        assert!(rest.len() <= self.bytes.len(), "a tail of the datagram");
        rest
    }
}

/// The type byte of a message.
pub fn kind(message: &Engine<'_>) -> u8 {
    let kind = match message {
        Engine::AddPlayer { .. } => ADD_PLAYER,
        Engine::AddPlayerResponse => ADD_PLAYER_RESPONSE,
        Engine::ConnectionRequest { .. } => CONNECTION_REQUEST,
        Engine::ConnectionResponse { .. } => CONNECTION_RESPONSE,
        Engine::Disconnection { .. } => DISCONNECTION,
        Engine::Tick { .. } => TICK,
        Engine::TickResponse { .. } => TICK_RESPONSE,
        Engine::ConnectionCheck { .. } => CONNECTION_CHECK,
        Engine::ConnectionCheckResponse { .. } => CONNECTION_CHECK_RESPONSE,
        Engine::RemovePlayer { .. } => REMOVE_PLAYER,
        Engine::StartGame { .. } => START_GAME,
        Engine::StartGameResponse { .. } => START_GAME_RESPONSE,
        Engine::WorldChecksum { .. } => WORLD_CHECKSUM,
        Engine::WorldChecksumResponse { .. } => WORLD_CHECKSUM_RESPONSE,
        Engine::ReconnectionRequest { .. } => RECONNECTION_REQUEST,
        Engine::ReconnectionResponse { .. } => RECONNECTION_RESPONSE,
        Engine::ServerIsAlive => SERVER_IS_ALIVE,
    };
    assert!((ADD_PLAYER..=SERVER_IS_ALIVE).contains(&kind), "an engine message type");
    assert_ne!(kind, 0x28, "the physics tick is local and never sent");
    kind
}

/// Writes `message` with its header into `out` (byte 0 zero, for [`super::original::seal`]),
/// returning its length.
pub fn encode(route: Route, message: &Engine<'_>, out: &mut [u8]) -> Result<u32, Error> {
    let mut w = Writer { bytes: out, at: 0 };
    w.put(&[0, kind(message), route.for_slot, route.from_slot])?;
    match *message {
        Engine::AddPlayer { slot, name } => {
            w.put(&[slot])?;
            w.text(name)?;
        }
        Engine::ConnectionRequest { behind_firewall, version, player, content } => {
            w.put(&[u8::from(behind_firewall)])?;
            w.text(version)?;
            w.text(player)?;
            w.put(&content.to_le_bytes())?;
        }
        Engine::ConnectionResponse { result, unread, slot, tick, version } => {
            w.put(&result.to_le_bytes())?;
            w.put(&[unread, slot])?;
            w.put(&tick.to_le_bytes())?;
            w.text(version)?;
        }
        Engine::Tick { number, ticks, unread, checksum, dump, count, messages } => {
            w.put(&number.to_le_bytes())?;
            w.put(&[ticks, unread, u8::from(checksum), u8::from(dump), count])?;
            w.put(messages)?;
        }
        Engine::TickResponse { first, number, second, count, messages } => {
            w.put(&first.to_le_bytes())?;
            w.put(&number.to_le_bytes())?;
            w.put(&second.to_le_bytes())?;
            w.put(&[count])?;
            w.put(messages)?;
        }
        _ => encode_short(&mut w, message)?,
    }
    let written = w.at;
    assert!(written >= HEADER_BYTES, "a header at least");
    assert!(crate::index(written) <= w.bytes.len(), "within the output");
    assert_eq!(w.bytes[2], route.for_slot, "the for-slot in byte 2");
    assert_eq!(w.bytes[3], route.from_slot, "the from-slot in byte 3");
    if let Engine::Tick { messages, .. } = *message {
        assert_eq!(
            crate::index(written),
            13 + messages.len(),
            "a tick's fixed fields and messages"
        );
    }
    assert_eq!(w.bytes[1], kind(message), "the type in byte 1");
    Ok(written)
}

/// The fixed-size bodies.
fn encode_short(w: &mut Writer<'_>, message: &Engine<'_>) -> Result<(), Error> {
    let before = w.at;
    match *message {
        Engine::Disconnection { exiting } => w.put(&[u8::from(exiting)])?,
        Engine::ConnectionCheck { time } | Engine::ConnectionCheckResponse { time } => {
            w.put(&time.to_le_bytes())?;
        }
        Engine::RemovePlayer { slot, out_of_sync, exiting, booted } => {
            w.put(&[slot, u8::from(out_of_sync), u8::from(exiting), u8::from(booted)])?;
        }
        Engine::StartGame { value } | Engine::StartGameResponse { value } => {
            w.put(&value.to_le_bytes())?;
        }
        Engine::WorldChecksum { tick, dump } => {
            w.put(&tick.to_le_bytes())?;
            w.put(&[u8::from(dump)])?;
        }
        Engine::WorldChecksumResponse { first, second } => {
            w.put(&first.to_le_bytes())?;
            w.put(&second.to_le_bytes())?;
        }
        Engine::ReconnectionRequest { tick, player } => {
            w.put(&tick.to_le_bytes())?;
            w.put(&player.to_le_bytes())?;
        }
        Engine::ReconnectionResponse { result, slot, tick } => {
            w.put(&result.to_le_bytes())?;
            w.put(&[slot])?;
            w.put(&tick.to_le_bytes())?;
        }
        Engine::ServerIsAlive | Engine::AddPlayerResponse => {}
        _ => unreachable!("the variable bodies are written by encode"),
    }
    assert!(w.at >= before, "the cursor moves forward");
    assert!(w.at - before <= SHORT_WIDTH_MAX, "a short body");
    assert_eq!(w.at - before, short_width(kind(message)), "the type's exact width");
    Ok(())
}

/// Reads an opened datagram: its route and message. Every field must be present. Bytes after
/// them are left unread, as `NEMessage::ConvertMemoryToMessage` (lle:1004cfee) leaves them: it is
/// given the bytes without their length.
pub fn decode(bytes: &[u8]) -> Result<(Route, Engine<'_>), Error> {
    let mut r = Reader { bytes, at: 0 };
    let header = r.take(HEADER_BYTES)?;
    let (kind, route) = (header[1], Route { for_slot: header[2], from_slot: header[3] });
    let message = match kind {
        ADD_PLAYER => Engine::AddPlayer { slot: r.u8()?, name: r.text()? },
        CONNECTION_REQUEST => Engine::ConnectionRequest {
            behind_firewall: (r.u8()? != 0),
            version: r.text()?,
            player: r.text()?,
            content: r.u32()?,
        },
        CONNECTION_RESPONSE => Engine::ConnectionResponse {
            result: i32::from_le_bytes(r.u32()?.to_le_bytes()),
            unread: r.u8()?,
            slot: r.u8()?,
            tick: r.u32()?,
            version: r.text()?,
        },
        TICK => Engine::Tick {
            number: r.u32()?,
            ticks: r.u8()?,
            unread: r.u8()?,
            checksum: (r.u8()? != 0),
            dump: (r.u8()? != 0),
            count: r.u8()?,
            messages: r.rest(),
        },
        TICK_RESPONSE => Engine::TickResponse {
            first: r.u32()?,
            number: r.u32()?,
            second: r.u16()?,
            count: r.u8()?,
            messages: r.rest(),
        },
        _ => decode_short(&mut r, kind)?,
    };
    assert!(crate::index(r.at) <= bytes.len(), "within the datagram");
    if let Engine::ConnectionRequest { version, player, .. } = message {
        assert!(version.len() + player.len() + 17 <= bytes.len(), "both strings inside");
    }
    if let Engine::Tick { messages, .. } = message {
        assert_eq!(messages.len() + 13, bytes.len(), "the game messages follow 13 bytes");
    }
    if let Engine::TickResponse { messages, .. } = message {
        assert_eq!(messages.len() + 15, bytes.len(), "the game messages follow 15 bytes");
    }
    assert_eq!(self::kind(&message), kind, "decoded as its type");
    assert!(r.at >= HEADER_BYTES, "past the header");
    Ok((route, message))
}

/// The fixed-size bodies.
fn decode_short<'a>(r: &mut Reader<'a>, kind: u8) -> Result<Engine<'a>, Error> {
    let before = r.at;
    let message = match kind {
        DISCONNECTION => Engine::Disconnection { exiting: (r.u8()? != 0) },
        CONNECTION_CHECK => Engine::ConnectionCheck { time: r.u32()? },
        CONNECTION_CHECK_RESPONSE => Engine::ConnectionCheckResponse { time: r.u32()? },
        REMOVE_PLAYER => Engine::RemovePlayer {
            slot: r.u8()?,
            out_of_sync: (r.u8()? != 0),
            exiting: (r.u8()? != 0),
            booted: (r.u8()? != 0),
        },
        START_GAME => Engine::StartGame { value: r.u32()? },
        START_GAME_RESPONSE => Engine::StartGameResponse { value: r.u32()? },
        WORLD_CHECKSUM => Engine::WorldChecksum { tick: r.u32()?, dump: (r.u8()? != 0) },
        WORLD_CHECKSUM_RESPONSE => {
            Engine::WorldChecksumResponse { first: r.u32()?, second: r.u32()? }
        }
        RECONNECTION_REQUEST => Engine::ReconnectionRequest { tick: r.u32()?, player: r.u32()? },
        RECONNECTION_RESPONSE => Engine::ReconnectionResponse {
            result: i32::from_le_bytes(r.u32()?.to_le_bytes()),
            slot: r.u8()?,
            tick: r.u32()?,
        },
        SERVER_IS_ALIVE => Engine::ServerIsAlive,
        ADD_PLAYER_RESPONSE => Engine::AddPlayerResponse,
        _ => return Err(Error::Kind),
    };
    assert!(r.at >= before, "the cursor moves forward");
    assert!(r.at - before <= SHORT_WIDTH_MAX, "a short body");
    assert_eq!(r.at - before, short_width(kind), "the type's exact width");
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROUTE: Route = Route { for_slot: EVERYONE, from_slot: FROM_HOST };

    /// Every message encodes and decodes back to itself, with its header in place.
    #[test]
    fn engine_messages_round_trip() {
        let messages = [
            Engine::AddPlayer { slot: 2, name: b"Probe" },
            Engine::AddPlayerResponse,
            Engine::ConnectionRequest {
                behind_firewall: true,
                version: b"1.0",
                player: b"Ada",
                content: 0x1234_5678,
            },
            Engine::ConnectionResponse {
                result: -1,
                unread: 0,
                slot: 2,
                tick: 40,
                version: b"1.0",
            },
            Engine::Disconnection { exiting: true },
            Engine::Tick {
                number: 7,
                ticks: 5,
                unread: 0,
                checksum: true,
                dump: false,
                count: 1,
                messages: &[0, 0x41, 0xff, 1, 0],
            },
            Engine::TickResponse { first: 9, number: 7, second: 3, count: 0, messages: &[] },
            Engine::ConnectionCheck { time: 1000 },
            Engine::ConnectionCheckResponse { time: 1000 },
            Engine::RemovePlayer { slot: 3, out_of_sync: true, exiting: false, booted: false },
            Engine::StartGame { value: 1 },
            Engine::StartGameResponse { value: 1 },
            Engine::WorldChecksum { tick: 40, dump: false },
            Engine::WorldChecksumResponse { first: 40, second: 0xdead_beef },
            Engine::ReconnectionRequest { tick: 812, player: 2 },
            Engine::ReconnectionResponse { result: 0, slot: 3, tick: 811 },
            Engine::ServerIsAlive,
        ];
        let mut out = [0u8; 64];
        for message in &messages {
            let length = encode(ROUTE, message, &mut out).unwrap();
            let bytes = &out[..length as usize];
            assert_eq!(bytes[..4], [0, kind(message), EVERYONE, FROM_HOST], "{message:?}");
            assert_eq!(decode(bytes), Ok((ROUTE, *message)), "{message:?}");
        }
    }

    /// The bytes are the original's layout: the join request's flag, its strings counted as
    /// text plus two and ended by two zeros, then the checksum, little-endian.
    #[test]
    fn a_join_request_is_laid_out_as_the_original_does() {
        let request = Engine::ConnectionRequest {
            behind_firewall: false,
            version: b"v1",
            player: b"P",
            content: 0x0102_0304,
        };
        let mut out = [0u8; 32];
        let length = encode(Route { for_slot: 0, from_slot: 0 }, &request, &mut out).unwrap();
        let expected =
            [0, 0x22, 0, 0, 0, 4, 0, 0, 0, b'v', b'1', 0, 0, 3, 0, 0, 0, b'P', 0, 0, 4, 3, 2, 1];
        assert_eq!(&out[..length as usize], &expected);
    }

    /// Short, unknown and malformed messages are refused, and so is text too long to send; bytes
    /// after a message's fields change nothing.
    #[test]
    fn malformed_messages_are_refused() {
        let mut out = [0u8; 16];
        let length = encode(ROUTE, &Engine::StartGame { value: 5 }, &mut out).unwrap() as usize;
        assert_eq!(decode(&out[..length - 1]), Err(Error::Truncated));
        assert_eq!(decode(&out[..=length]), Ok((ROUTE, Engine::StartGame { value: 5 })));
        assert_eq!(decode(&[0, 0x99, 0, 0]), Err(Error::Kind));
        assert_eq!(decode(&[0, CONNECTION_REQUEST, 0, 0, 0, 1, 0, 0, 0]), Err(Error::Text));
        let long = [b'x'; 300];
        let mut big = [0u8; 400];
        let join = Engine::ConnectionRequest {
            behind_firewall: false,
            version: &long,
            player: b"",
            content: 0,
        };
        assert_eq!(encode(ROUTE, &join, &mut big), Err(Error::Text));
        assert_eq!(
            encode(ROUTE, &Engine::StartGame { value: 5 }, &mut out[..6]),
            Err(Error::Truncated)
        );
    }
}
