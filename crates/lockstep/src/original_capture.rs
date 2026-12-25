//! Packet captures of the original's games (`notes/private/parity-runbook.md` 11): the pcap and
//! pcapng
//! files that `pktmon etl2pcap` (Windows) and `tcpdump` write, read in place, and the link,
//! IPv4 and UDP or TCP headers around each packet's payload. The game's own datagrams inside
//! are opened with [`super::original::crypt`] and read with the message modules.
//!
//! Also the writer the tests and `cargo capture trace` use to make a capture: a pcapng section
//! with one Ethernet interface, and Ethernet, IPv4 and UDP headers around a payload.
//!
//! Formats, from their public specifications: pcap is a 24-byte file header (the magic gives
//! the byte order and whether times are in micro- or nanoseconds, the last word the link type)
//! and a 16-byte header before each packet. pcapng is a list of blocks, each its type, its total
//! length, a body and the length again; a section header (its byte-order magic) starts each
//! section, interface descriptions give each interface's link type and time resolution, and
//! enhanced, simple and (obsolete) packet blocks hold the packets. Other blocks are skipped.

/// The link types read: BSD loopback, Ethernet, raw IP (three numberings), and Linux cooked
/// captures (both versions).
pub const LINK_NULL: u16 = 0;
pub const LINK_ETHERNET: u16 = 1;
pub const LINK_RAW_OLD: u16 = 12;
pub const LINK_RAW: u16 = 101;
pub const LINK_LINUX_SLL: u16 = 113;
pub const LINK_IPV4: u16 = 228;
pub const LINK_LINUX_SLL2: u16 = 276;
/// Interfaces one pcapng section may describe.
pub const INTERFACES_MAX: u32 = 64;
/// The bytes the writer puts before the first packet: a section header and one interface.
pub const HEADER_BYTES: u32 = 28 + 20;
/// The bytes the writer puts around a packet's data, and around a UDP payload.
pub const PACKET_OVERHEAD_BYTES: u32 = 32;
pub const UDP_FRAME_OVERHEAD_BYTES: u32 = 14 + 20 + 8;
/// The largest UDP payload the writer frames (one IPv4 datagram).
pub const UDP_PAYLOAD_BYTES_MAX: u32 = 65_535 - 20 - 8;

const PCAP_MICROSECONDS: u32 = 0xa1b2_c3d4;
const PCAP_NANOSECONDS: u32 = 0xa1b2_3c4d;
const SECTION_HEADER: u32 = 0x0a0d_0d0a;
const BYTE_ORDER_MAGIC: u32 = 0x1a2b_3c4d;
const INTERFACE_DESCRIPTION: u32 = 1;
const PACKET_OBSOLETE: u32 = 2;
const SIMPLE_PACKET: u32 = 3;
const ENHANCED_PACKET: u32 = 6;
/// The smallest block: its type and both lengths.
const BLOCK_BYTES_MIN: u32 = 12;
/// The interface option giving the time resolution.
const OPTION_TIME_RESOLUTION: u16 = 9;
const ETHERNET_IPV4: u16 = 0x0800;
const ETHERNET_VLAN: u16 = 0x8100;
const PROTOCOL_TCP: u8 = 6;
const PROTOCOL_UDP: u8 = 17;

const _: () = assert!(HEADER_BYTES == 48, "a section header and an interface description");
const _: () = assert!(UDP_FRAME_OVERHEAD_BYTES == 42, "Ethernet, IPv4 and UDP headers");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Neither a pcap nor a pcapng file, or a block that contradicts its own lengths.
    Format,
    /// Ends inside a header or a block, or the output buffer is too small.
    Truncated,
    /// A file of 4 GiB or more.
    Size,
    /// A link type this reader does not open.
    Link,
    /// Not an IPv4 packet (IPv6, ARP and the rest).
    NotIpv4,
    /// A fragment of a larger IPv4 datagram.
    Fragment,
    /// Neither UDP nor TCP.
    Protocol,
}

/// An IPv4 address and a port.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Endpoint {
    pub address: [u8; 4],
    pub port: u16,
}

/// One packet as captured: its time in microseconds since 1970 (or since the capture's own
/// origin), its interface's link type, and its bytes from the link header on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Packet<'a> {
    pub time_us: u64,
    pub link: u16,
    pub data: &'a [u8],
}

/// UDP, or TCP with its sequence number and flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    Udp,
    Tcp { sequence: u32, flags: u8 },
}

/// A packet's transport header and payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment<'a> {
    pub source: Endpoint,
    pub target: Endpoint,
    pub transport: Transport,
    pub payload: &'a [u8],
}

/// How an interface counts time: ticks of 10^-n or of 2^-n seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Resolution {
    Decimal(u8),
    Binary(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Interface {
    link: u16,
    resolution: Resolution,
}

const MICROSECONDS: Resolution = Resolution::Decimal(6);
const NO_INTERFACE: Interface = Interface { link: u16::MAX, resolution: MICROSECONDS };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Pcap { link: u16, nanoseconds: bool },
    Pcapng,
}

/// A capture being read, packet by packet.
#[derive(Clone, Debug)]
pub struct Capture<'a> {
    bytes: &'a [u8],
    at: u32,
    format: Format,
    big_endian: bool,
    interfaces: [Interface; INTERFACES_MAX as usize],
    interface_count: u32,
}

/// A `u16` at `at`, in the capture's byte order.
fn u16_at(bytes: &[u8], at: u32, big_endian: bool) -> Result<u16, Error> {
    let start = crate::index(at);
    let field = bytes.get(start..start + 2).ok_or(Error::Truncated)?;
    let pair = [field[0], field[1]];
    assert_eq!(field.len(), 2, "two bytes");
    assert!(start + 2 <= bytes.len(), "within the bytes");
    Ok(if big_endian { u16::from_be_bytes(pair) } else { u16::from_le_bytes(pair) })
}

/// A `u32` at `at`, in the capture's byte order.
fn u32_at(bytes: &[u8], at: u32, big_endian: bool) -> Result<u32, Error> {
    let start = crate::index(at);
    let field = bytes.get(start..start + 4).ok_or(Error::Truncated)?;
    let quad = [field[0], field[1], field[2], field[3]];
    assert_eq!(field.len(), 4, "four bytes");
    assert!(start + 4 <= bytes.len(), "within the bytes");
    Ok(if big_endian { u32::from_be_bytes(quad) } else { u32::from_le_bytes(quad) })
}

/// `count` bytes at `at`.
fn slice_at(bytes: &[u8], at: u32, count: u32) -> Result<&[u8], Error> {
    let end = at.checked_add(count).ok_or(Error::Truncated)?;
    let slice = bytes.get(crate::index(at)..crate::index(end)).ok_or(Error::Truncated)?;
    assert_eq!(slice.len(), crate::index(count), "as many as asked");
    assert!(crate::index(end) <= bytes.len(), "within the bytes");
    Ok(slice)
}

/// Microseconds from `ticks` at `resolution`, saturating far past any real capture.
fn microseconds(ticks: u64, resolution: Resolution) -> u64 {
    let wide = u128::from(ticks);
    let value = match resolution {
        Resolution::Decimal(power) if power >= 6 => wide / 10u128.pow(u32::from(power - 6)),
        Resolution::Decimal(power) => wide * 10u128.pow(u32::from(6 - power)),
        Resolution::Binary(power) => (wide * 1_000_000) >> power,
    };
    assert!(matches!(resolution, Resolution::Decimal(p) | Resolution::Binary(p) if p <= 63));
    assert!(resolution != MICROSECONDS || value == wide, "microseconds unchanged");
    u64::try_from(value).unwrap_or(u64::MAX)
}

impl<'a> Capture<'a> {
    /// Opens a capture: its file or first section header.
    pub fn open(bytes: &'a [u8]) -> Result<Capture<'a>, Error> {
        if u32::try_from(bytes.len()).is_err() {
            return Err(Error::Size);
        }
        let magic = u32_at(bytes, 0, false)?;
        let mut capture = Capture {
            bytes,
            at: 0,
            format: Format::Pcapng,
            big_endian: false,
            interfaces: [NO_INTERFACE; INTERFACES_MAX as usize],
            interface_count: 0,
        };
        if magic == SECTION_HEADER {
            // Read by `next`, which also takes the sections after the first.
            assert_eq!(capture.at, 0, "the section header is the first block");
            return Ok(capture);
        }
        let (big_endian, nanoseconds) = match magic {
            PCAP_MICROSECONDS => (false, false),
            PCAP_NANOSECONDS => (false, true),
            _ if magic.swap_bytes() == PCAP_MICROSECONDS => (true, false),
            _ if magic.swap_bytes() == PCAP_NANOSECONDS => (true, true),
            _ => return Err(Error::Format),
        };
        // The link type is the low 16 bits of the last word; the rest flag a frame check.
        let link = u32_at(bytes, 20, big_endian)? & 0xffff;
        let link = u16::try_from(link).expect("masked to 16 bits");
        capture.format = Format::Pcap { link, nanoseconds };
        capture.big_endian = big_endian;
        capture.at = 24;
        assert!(crate::index(capture.at) <= bytes.len(), "past the file header");
        assert!(matches!(capture.format, Format::Pcap { .. }), "a pcap file");
        Ok(capture)
    }

    /// Whether the capture is pcapng (or classic pcap).
    pub fn is_pcapng(&self) -> bool {
        let pcapng = self.format == Format::Pcapng;
        assert!(pcapng || self.interface_count == 0, "pcap has no interface blocks");
        assert!(crate::index(self.at) <= self.bytes.len(), "the cursor inside the file");
        pcapng
    }

    /// The next packet, or none at the end of the file.
    pub fn next_packet(&mut self) -> Result<Option<Packet<'a>>, Error> {
        let before = self.at;
        let packet = match self.format {
            Format::Pcap { link, nanoseconds } => self.next_record(link, nanoseconds)?,
            Format::Pcapng => self.next_block()?,
        };
        assert!(self.at >= before, "the cursor moves forward");
        assert!(packet.is_none() || self.at > before, "a packet is consumed");
        Ok(packet)
    }

    /// A classic pcap record.
    fn next_record(&mut self, link: u16, nanoseconds: bool) -> Result<Option<Packet<'a>>, Error> {
        if crate::index(self.at) == self.bytes.len() {
            return Ok(None);
        }
        let big = self.big_endian;
        let seconds = u64::from(u32_at(self.bytes, self.at, big)?);
        let fraction = u64::from(u32_at(self.bytes, self.at + 4, big)?);
        let captured = u32_at(self.bytes, self.at + 8, big)?;
        let data = slice_at(self.bytes, self.at + 16, captured)?;
        let fraction_us = if nanoseconds { fraction / 1000 } else { fraction };
        self.at += 16 + captured;
        assert!(crate::index(self.at) <= self.bytes.len(), "the record inside the file");
        assert_eq!(data.len(), crate::index(captured), "the captured bytes");
        let time_us = seconds.saturating_mul(1_000_000).saturating_add(fraction_us);
        Ok(Some(Packet { time_us, link, data }))
    }

    /// The pcapng blocks up to the next packet, skipping the others. Bounded: every block takes
    /// at least [`BLOCK_BYTES_MIN`] bytes.
    fn next_block(&mut self) -> Result<Option<Packet<'a>>, Error> {
        let length = u32::try_from(self.bytes.len()).expect("checked at open");
        for _ in 0..=length / BLOCK_BYTES_MIN {
            if self.at == length {
                return Ok(None);
            }
            let kind = u32_at(self.bytes, self.at, self.big_endian)?;
            if kind == SECTION_HEADER {
                self.section()?;
            }
            let total = u32_at(self.bytes, self.at + 4, self.big_endian)?;
            if total < BLOCK_BYTES_MIN || total % 4 != 0 {
                return Err(Error::Format);
            }
            let block = slice_at(self.bytes, self.at, total)?;
            if u32_at(block, total - 4, self.big_endian)? != total {
                return Err(Error::Format);
            }
            self.at += total;
            let packet = self.block(kind, block)?;
            assert!(self.at <= length, "the block inside the file");
            if packet.is_some() {
                return Ok(packet);
            }
        }
        assert!(self.at <= length, "never past the end");
        Err(Error::Format)
    }

    /// A section header: its byte order, and no interfaces yet.
    fn section(&mut self) -> Result<(), Error> {
        let magic = u32_at(self.bytes, self.at + 8, false)?;
        self.big_endian = match magic {
            BYTE_ORDER_MAGIC => false,
            _ if magic.swap_bytes() == BYTE_ORDER_MAGIC => true,
            _ => return Err(Error::Format),
        };
        self.interface_count = 0;
        assert_eq!(u32_at(self.bytes, self.at + 8, self.big_endian), Ok(BYTE_ORDER_MAGIC));
        assert_eq!(self.interface_count, 0, "a section starts without interfaces");
        Ok(())
    }

    /// One whole block: an interface is kept, a packet returned, anything else skipped.
    fn block(&mut self, kind: u32, block: &'a [u8]) -> Result<Option<Packet<'a>>, Error> {
        let big = self.big_endian;
        let total = u32::try_from(block.len()).expect("a block within the file");
        let packet = match kind {
            INTERFACE_DESCRIPTION => {
                self.interface(block)?;
                None
            }
            ENHANCED_PACKET | PACKET_OBSOLETE => {
                let interface = if kind == ENHANCED_PACKET {
                    u32_at(block, 8, big)?
                } else {
                    u32::from(u16_at(block, 8, big)?)
                };
                let ticks =
                    (u64::from(u32_at(block, 12, big)?) << 32) | u64::from(u32_at(block, 16, big)?);
                let captured = u32_at(block, 20, big)?;
                if captured > total.saturating_sub(32) {
                    return Err(Error::Format);
                }
                Some(self.packet(interface, ticks, slice_at(block, 28, captured)?)?)
            }
            SIMPLE_PACKET => {
                let original = u32_at(block, 8, big)?;
                let captured = original.min(total.saturating_sub(16));
                Some(self.packet(0, 0, slice_at(block, 12, captured)?)?)
            }
            _ => None,
        };
        assert!(total >= BLOCK_BYTES_MIN, "a whole block");
        assert!(packet.is_none_or(|p| p.data.len() < block.len()), "the data inside the block");
        Ok(packet)
    }

    fn packet(&self, interface: u32, ticks: u64, data: &'a [u8]) -> Result<Packet<'a>, Error> {
        if interface >= self.interface_count {
            return Err(Error::Format);
        }
        let described = self.interfaces[crate::index(interface)];
        assert!(interface < INTERFACES_MAX, "a described interface");
        assert_ne!(described, NO_INTERFACE, "described before use");
        let time_us = microseconds(ticks, described.resolution);
        Ok(Packet { time_us, link: described.link, data })
    }

    /// An interface description: its link type and its time resolution option.
    fn interface(&mut self, block: &[u8]) -> Result<(), Error> {
        if self.interface_count == INTERFACES_MAX {
            return Err(Error::Format);
        }
        let big = self.big_endian;
        let link = u16_at(block, 8, big)?;
        let mut resolution = MICROSECONDS;
        let end = u32::try_from(block.len()).expect("a block") - 4;
        let mut at = 16;
        // Bounded: every option takes at least four bytes.
        for _ in 0..block.len() / 4 {
            if at + 4 > end {
                break;
            }
            let (code, length) = (u16_at(block, at, big)?, u16_at(block, at + 2, big)?);
            if code == 0 {
                break;
            }
            if code == OPTION_TIME_RESOLUTION && length == 1 {
                let value = *block.get(crate::index(at + 4)).ok_or(Error::Truncated)?;
                let power = value & 0x7f;
                if power > 63 {
                    return Err(Error::Format);
                }
                resolution = if value & 0x80 == 0 {
                    Resolution::Decimal(power)
                } else {
                    Resolution::Binary(power)
                };
            }
            at += 4 + u32::from(length).next_multiple_of(4);
        }
        self.interfaces[crate::index(self.interface_count)] = Interface { link, resolution };
        self.interface_count += 1;
        assert!(self.interface_count <= INTERFACES_MAX, "a bounded table");
        assert_ne!(self.interfaces[0], NO_INTERFACE, "the first is described");
        Ok(())
    }
}

/// The IPv4 packet inside a link-layer frame.
fn ipv4(link: u16, frame: &[u8]) -> Result<&[u8], Error> {
    let packet = match link {
        LINK_ETHERNET => {
            let mut at = 12;
            let mut kind = u16_at(frame, at, true)?;
            if kind == ETHERNET_VLAN {
                at += 4;
                kind = u16_at(frame, at, true)?;
            }
            if kind != ETHERNET_IPV4 {
                return Err(Error::NotIpv4);
            }
            &frame[crate::index(at + 2)..]
        }
        LINK_NULL => {
            // The family in the capturing host's order: 2 is IPv4 either way round.
            let family = u32_at(frame, 0, false)?;
            if family != 2 && family.swap_bytes() != 2 {
                return Err(Error::NotIpv4);
            }
            &frame[4..]
        }
        LINK_RAW | LINK_RAW_OLD | LINK_IPV4 => frame,
        LINK_LINUX_SLL | LINK_LINUX_SLL2 => {
            let (at, header) = if link == LINK_LINUX_SLL { (14, 16) } else { (0, 20) };
            if u16_at(frame, at, true)? != ETHERNET_IPV4 {
                return Err(Error::NotIpv4);
            }
            frame.get(header..).ok_or(Error::Truncated)?
        }
        _ => return Err(Error::Link),
    };
    assert!(packet.len() <= frame.len(), "inside the frame");
    assert!(link != LINK_ETHERNET || packet.len() + 14 <= frame.len(), "after a link header");
    Ok(packet)
}

/// The UDP or TCP segment of an IPv4 packet in a frame of link type `link`.
pub fn segment(link: u16, frame: &[u8]) -> Result<Segment<'_>, Error> {
    let packet = ipv4(link, frame)?;
    let first = *packet.first().ok_or(Error::Truncated)?;
    if first >> 4 != 4 {
        return Err(Error::NotIpv4);
    }
    let header = u32::from(first & 0x0f) * 4;
    let total = u32::from(u16_at(packet, 2, true)?);
    let fragment = u16_at(packet, 6, true)?;
    if header < 20 || total < header {
        return Err(Error::Format);
    }
    // More fragments, or an offset: a piece of a datagram the game never sends.
    if fragment & 0x3fff != 0 {
        return Err(Error::Fragment);
    }
    // Ethernet pads short frames, so the IPv4 length decides where the packet ends.
    let packet = slice_at(packet, 0, total)?;
    let address = |at: u32| -> Result<[u8; 4], Error> {
        let field = slice_at(packet, at, 4)?;
        Ok([field[0], field[1], field[2], field[3]])
    };
    let (source_address, target_address) = (address(12)?, address(16)?);
    let protocol = packet[9];
    let body = &packet[crate::index(header)..];
    let ports = (u16_at(body, 0, true)?, u16_at(body, 2, true)?);
    let (transport, payload) = match protocol {
        PROTOCOL_UDP => {
            let length = u32::from(u16_at(body, 4, true)?);
            if length < 8 {
                return Err(Error::Format);
            }
            (Transport::Udp, slice_at(body, 8, length - 8)?)
        }
        PROTOCOL_TCP => {
            let sequence = u32_at(body, 4, true)?;
            let offset = u32::from(*body.get(12).ok_or(Error::Truncated)? >> 4) * 4;
            let flags = *body.get(13).ok_or(Error::Truncated)?;
            let data = body.get(crate::index(offset)..).ok_or(Error::Truncated)?;
            (Transport::Tcp { sequence, flags }, data)
        }
        _ => return Err(Error::Protocol),
    };
    let source = Endpoint { address: source_address, port: ports.0 };
    let target = Endpoint { address: target_address, port: ports.1 };
    assert!(payload.len() + 20 <= packet.len(), "the payload after the headers");
    assert!(header >= 20, "an IPv4 header is at least 20 bytes");
    Ok(Segment { source, target, transport, payload })
}

/// Copies `fields` into `out` at `at`, returning the end.
fn put(out: &mut [u8], at: u32, fields: &[u8]) -> Result<u32, Error> {
    let count = u32::try_from(fields.len()).map_err(|_| Error::Truncated)?;
    let end = at.checked_add(count).ok_or(Error::Truncated)?;
    let target = out.get_mut(crate::index(at)..crate::index(end)).ok_or(Error::Truncated)?;
    target.copy_from_slice(fields);
    assert!(end >= at, "forward");
    assert!(crate::index(end) <= out.len(), "within the buffer");
    Ok(end)
}

/// A little-endian pcapng section header and one Ethernet interface (microseconds, no snap
/// length): [`HEADER_BYTES`] bytes.
pub fn write_header(out: &mut [u8]) -> Result<u32, Error> {
    let mut at = put(out, 0, &SECTION_HEADER.to_le_bytes())?;
    at = put(out, at, &28u32.to_le_bytes())?;
    at = put(out, at, &BYTE_ORDER_MAGIC.to_le_bytes())?;
    at = put(out, at, &[1, 0, 0, 0])?;
    at = put(out, at, &u64::MAX.to_le_bytes())?;
    at = put(out, at, &28u32.to_le_bytes())?;
    at = put(out, at, &INTERFACE_DESCRIPTION.to_le_bytes())?;
    at = put(out, at, &20u32.to_le_bytes())?;
    at = put(out, at, &u32::from(LINK_ETHERNET).to_le_bytes())?;
    at = put(out, at, &0u32.to_le_bytes())?;
    at = put(out, at, &20u32.to_le_bytes())?;
    assert_eq!(at, HEADER_BYTES, "both blocks");
    assert_eq!(out[0..4], SECTION_HEADER.to_le_bytes(), "a section first");
    Ok(at)
}

/// An enhanced packet block for interface 0 holding `data`, captured whole, at `time_us`.
pub fn write_packet(out: &mut [u8], time_us: u64, data: &[u8]) -> Result<u32, Error> {
    let captured = u32::try_from(data.len()).map_err(|_| Error::Truncated)?;
    let padded = captured.checked_next_multiple_of(4).ok_or(Error::Truncated)?;
    let total = padded.checked_add(PACKET_OVERHEAD_BYTES).ok_or(Error::Truncated)?;
    let time = time_us.to_le_bytes();
    let mut at = put(out, 0, &ENHANCED_PACKET.to_le_bytes())?;
    at = put(out, at, &total.to_le_bytes())?;
    at = put(out, at, &0u32.to_le_bytes())?;
    // The high word first, each word in the section's order.
    at = put(out, at, &time[4..8])?;
    at = put(out, at, &time[0..4])?;
    at = put(out, at, &captured.to_le_bytes())?;
    at = put(out, at, &captured.to_le_bytes())?;
    at = put(out, at, data)?;
    at = put(out, at, &[0, 0, 0][..crate::index(padded - captured)])?;
    at = put(out, at, &total.to_le_bytes())?;
    assert_eq!(at, total, "the whole block");
    assert_eq!(total % 4, 0, "blocks are word-aligned");
    Ok(at)
}

/// The IPv4 header checksum: the ones' complement of the ones' complement sum of its words.
fn ip_checksum(header: &[u8]) -> u16 {
    assert_eq!(header.len(), 20, "a header without options");
    let mut sum = 0u32;
    for pair in header.chunks_exact(2) {
        sum += u32::from(u16::from_be_bytes([pair[0], pair[1]]));
    }
    // Two folds carry every overflow of ten words back in.
    sum = (sum & 0xffff) + (sum >> 16);
    sum = (sum & 0xffff) + (sum >> 16);
    assert!(sum <= 0xffff, "folded");
    !u16::try_from(sum).expect("folded to 16 bits")
}

/// An Ethernet frame holding an IPv4 UDP datagram from `source` to `target` (UDP checksum 0,
/// which IPv4 allows): its length.
pub fn frame_udp(
    source: Endpoint,
    target: Endpoint,
    payload: &[u8],
    out: &mut [u8],
) -> Result<u32, Error> {
    let payload_bytes = u32::try_from(payload.len()).map_err(|_| Error::Truncated)?;
    if payload_bytes > UDP_PAYLOAD_BYTES_MAX {
        return Err(Error::Truncated);
    }
    let udp = u16::try_from(payload_bytes + 8).expect("checked above");
    let total = u16::try_from(payload_bytes + 28).expect("checked above");
    let mut ip = [0u8; 20];
    ip[0] = 0x45;
    ip[2..4].copy_from_slice(&total.to_be_bytes());
    ip[8] = 64;
    ip[9] = PROTOCOL_UDP;
    ip[12..16].copy_from_slice(&source.address);
    ip[16..20].copy_from_slice(&target.address);
    let checksum = ip_checksum(&ip);
    ip[10..12].copy_from_slice(&checksum.to_be_bytes());
    let mut at = put(out, 0, &[0x02, 0, 0, 0, 0, 2, 0x02, 0, 0, 0, 0, 1])?;
    at = put(out, at, &ETHERNET_IPV4.to_be_bytes())?;
    at = put(out, at, &ip)?;
    at = put(out, at, &source.port.to_be_bytes())?;
    at = put(out, at, &target.port.to_be_bytes())?;
    at = put(out, at, &udp.to_be_bytes())?;
    at = put(out, at, &[0, 0])?;
    at = put(out, at, payload)?;
    assert_eq!(at, payload_bytes + UDP_FRAME_OVERHEAD_BYTES, "headers and payload");
    assert_eq!(ip_checksum(&ip), 0, "a header with its checksum sums to zero");
    Ok(at)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;

    const HOST: Endpoint = Endpoint { address: [10, 0, 0, 9], port: 33334 };
    const CLIENT: Endpoint = Endpoint { address: [10, 0, 0, 12], port: 50533 };

    /// A capture of two datagrams written by this module.
    fn two(out: &mut [u8; 512]) -> u32 {
        let mut at = write_header(out).unwrap();
        let mut frame = [0u8; 128];
        for (time, (from, to, payload)) in
            [(7, (HOST, CLIENT, &b"\x01\x26"[..])), (1_000_009, (CLIENT, HOST, &b"abcde"[..]))]
        {
            let length = frame_udp(from, to, payload, &mut frame).unwrap() as usize;
            at += write_packet(&mut out[at as usize..], time, &frame[..length]).unwrap();
        }
        at
    }

    /// What the writer makes reads back: two packets with their times, Ethernet link type, the
    /// endpoints and the payloads; then the end.
    #[test]
    fn written_captures_read_back() {
        let mut out = [0u8; 512];
        let length = two(&mut out) as usize;
        let mut capture = Capture::open(&out[..length]).unwrap();
        assert!(capture.is_pcapng());
        let first = capture.next_packet().unwrap().unwrap();
        assert_eq!((first.time_us, first.link), (7, LINK_ETHERNET));
        let read = segment(first.link, first.data).unwrap();
        assert_eq!((read.source, read.target), (HOST, CLIENT));
        assert_eq!((read.transport, read.payload), (Transport::Udp, &b"\x01\x26"[..]));
        let second = capture.next_packet().unwrap().unwrap();
        assert_eq!(second.time_us, 1_000_009);
        assert_eq!(segment(second.link, second.data).unwrap().payload, b"abcde");
        assert_eq!(capture.next_packet(), Ok(None));
    }

    /// A classic pcap file, big-endian with nanoseconds and raw IPv4 links, as another tool
    /// might write it, reads the same packet; its time is in microseconds.
    #[test]
    fn classic_pcap_reads() {
        let mut frame = [0u8; 64];
        let length = frame_udp(CLIENT, HOST, b"xy", &mut frame).unwrap() as usize;
        let ip = &frame[14..length];
        let mut file = Vec::new();
        file.extend_from_slice(&PCAP_NANOSECONDS.to_be_bytes());
        file.extend_from_slice(&[0, 2, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff]);
        file.extend_from_slice(&u32::from(LINK_RAW).to_be_bytes());
        file.extend_from_slice(&3u32.to_be_bytes());
        file.extend_from_slice(&5_000u32.to_be_bytes());
        file.extend_from_slice(&u32::try_from(ip.len()).unwrap().to_be_bytes());
        file.extend_from_slice(&u32::try_from(ip.len()).unwrap().to_be_bytes());
        file.extend_from_slice(ip);
        let mut capture = Capture::open(&file).unwrap();
        assert!(!capture.is_pcapng());
        let packet = capture.next_packet().unwrap().unwrap();
        assert_eq!((packet.time_us, packet.link), (3_000_005, LINK_RAW));
        assert_eq!(segment(packet.link, packet.data).unwrap().payload, b"xy");
        assert_eq!(capture.next_packet(), Ok(None));
    }

    /// Damaged captures are errors, never panics: a cut block, a wrong trailing length, an
    /// unknown magic, a packet on an undescribed interface; other link and network layers are
    /// named, and a fragment is refused.
    #[test]
    fn damage_is_an_error() {
        let mut out = [0u8; 512];
        let length = two(&mut out) as usize;
        let mut cut = Capture::open(&out[..length - 1]).unwrap();
        assert!(cut.next_packet().is_ok(), "the first packet is whole");
        assert_eq!(cut.next_packet(), Err(Error::Truncated));
        let mut wrong = out;
        wrong[length - 1] ^= 1;
        let mut capture = Capture::open(&wrong[..length]).unwrap();
        capture.next_packet().unwrap();
        assert_eq!(capture.next_packet(), Err(Error::Format));
        assert_eq!(Capture::open(&[1, 2, 3, 4]).err(), Some(Error::Format));
        let mut orphan = out;
        orphan[28..32].copy_from_slice(&0x99u32.to_le_bytes());
        assert_eq!(Capture::open(&orphan[..length]).unwrap().next_packet(), Err(Error::Format));
        let mut frame = [0u8; 64];
        let size = frame_udp(HOST, CLIENT, b"z", &mut frame).unwrap() as usize;
        assert_eq!(segment(LINK_RAW, &frame[..size]), Err(Error::NotIpv4));
        assert_eq!(segment(147, &frame[..size]), Err(Error::Link));
        frame[14 + 6] = 0x20;
        assert_eq!(segment(LINK_ETHERNET, &frame[..size]), Err(Error::Fragment));
    }

    /// Interface time resolutions: nanoseconds (10^-9) and 2^-10 seconds become microseconds.
    #[test]
    fn time_resolutions_become_microseconds() {
        assert_eq!(microseconds(2_500, Resolution::Decimal(9)), 2);
        assert_eq!(microseconds(3, Resolution::Decimal(3)), 3_000);
        assert_eq!(microseconds(1024, Resolution::Binary(10)), 1_000_000);
        assert_eq!(microseconds(42, MICROSECONDS), 42);
    }
}
