//! The original's packed unit ids: the payload of its multi-unit selection messages, select
//! units (0x4e), add units to the selected group (0x4f) and add and remove units (0x50)
//! (`notes/network_messages.md` 3.3).
//!
//! A unit id is its owner in the top byte, a middle sixteen bits and a low byte. The payload
//! (`EEMSelectUnits` `+0x34`, its byte count at `+0x134`) is the owner's number once, then
//! groups: a header byte whose top two bits say how the group's middle bits follow and whose low
//! six bits count the group's ids, then each id's low byte. Kind 0 has middle bits 0 and nothing
//! more; kind 1 one byte of middle bits; kind 2 two bytes, high first; kind 3 nothing and no ids
//! (the empty selection is the one byte 0xff).
//!
//! Writing (`FUN_004bd15a`, from the constructor `EEMSelectUnits` 004bd072): the selection is
//! grouped by middle bits in ascending order (a `std::map`), each group's ids in selection
//! order, and at most 63 ids in all go out; the owner byte is the sender's player number, not
//! read from the ids. Reading (`FUN_004bd2c4`, from `ImportMessage` 004bd436) walks the groups
//! until it stands exactly on the byte count. The original reads past the count when a group
//! overruns it; the port refuses such a payload.

/// The most ids one payload carries (`FUN_004bd15a`'s `local_c`, 0x3f).
pub const PACKED_IDS_MAX: u32 = 63;
/// The most bytes a payload holds: its count is a byte, and the receiver's buffer is 0x100.
pub const PACKED_BYTES_MAX: u32 = 255;
/// The most ids a payload can decode to: every byte but the owner's an id.
pub const DECODED_IDS_MAX: u32 = PACKED_BYTES_MAX - 1;
/// The most units the writer is given: the port's largest selection.
pub const SELECTION_MAX: u32 = super::original_orders::SELECTED_MAX;

const _: () = assert!(4 * PACKED_IDS_MAX < PACKED_BYTES_MAX, "the worst case fits");
const _: () = assert!(PACKED_IDS_MAX == 0x3f, "six bits of count");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// No owner byte, or no group after it.
    Empty,
    /// A group runs past the byte count.
    Overrun,
    /// More units than a selection holds.
    Full,
}

/// The middle sixteen bits of a unit id: what the writer groups by.
fn middle(id: u32) -> u32 {
    let bits = (id >> 8) & 0xffff;
    assert!(bits <= 0xffff, "sixteen bits");
    assert_eq!(bits << 8, id & 0x00ff_ff00, "the id's middle");
    bits
}

/// Writes `selected`, sent by player `owner`, as a packed payload into `out`: its byte count
/// (`FUN_004bd15a`). Groups go out by ascending middle bits, each in selection order, until 63
/// ids are written.
pub fn encode(owner: u8, selected: &[u32], out: &mut [u8; 256]) -> Result<u8, Error> {
    if selected.len() > crate::index(SELECTION_MAX) {
        return Err(Error::Full);
    }
    // The selection's positions ordered by middle bits, equals in selection order: a stable
    // insertion sort, as the map's per-key vectors keep insertion order.
    let mut order = [0u16; SELECTION_MAX as usize];
    let count = selected.len();
    for at in 0..count {
        let mut place = at;
        while place > 0 && middle(selected[usize::from(order[place - 1])]) > middle(selected[at]) {
            order[place] = order[place - 1];
            place -= 1;
        }
        order[place] = u16::try_from(at).expect("a bounded selection");
    }
    out[0] = owner;
    let mut length = 1usize;
    let mut left = PACKED_IDS_MAX as usize;
    let mut start = 0usize;
    while start < count && left > 0 {
        let key = middle(selected[usize::from(order[start])]);
        let mut end = start;
        while end < count && middle(selected[usize::from(order[end])]) == key {
            end += 1;
        }
        let take = (end - start).min(left);
        let header = u8::try_from(take).expect("at most 63");
        let [_, _, high, low] = key.to_be_bytes();
        if key == 0 {
            out[length] = header;
            length += 1;
        } else if key < 0x100 {
            out[length..length + 2].copy_from_slice(&[header + 0x40, low]);
            length += 2;
        } else {
            out[length..length + 3].copy_from_slice(&[header + 0x80, high, low]);
            length += 3;
        }
        for position in &order[start..start + take] {
            out[length] = selected[usize::from(*position)].to_le_bytes()[0];
            length += 1;
        }
        left -= take;
        start = end;
    }
    if length == 1 {
        out[1] = 0xff;
        length = 2;
    }
    assert!(length >= 2, "the owner and a group at least");
    assert!(length <= PACKED_BYTES_MAX as usize, "within the count byte");
    assert_eq!(out[0], owner, "the owner first");
    Ok(u8::try_from(length).expect("checked above"))
}

/// Reads a packed payload of `bytes` (its byte count is their length) into `ids`: how many
/// (`FUN_004bd2c4`). Each id is the owner byte, the group's middle bits and its low byte.
pub fn decode(bytes: &[u8], ids: &mut [u32; DECODED_IDS_MAX as usize]) -> Result<u32, Error> {
    if bytes.len() < 2 {
        return Err(Error::Empty);
    }
    if bytes.len() > PACKED_BYTES_MAX as usize {
        return Err(Error::Overrun);
    }
    let owner = u32::from(bytes[0]) << 24;
    let at_byte = |at: usize| bytes.get(at).copied().map(u32::from).ok_or(Error::Overrun);
    let mut count = 0usize;
    let mut at = 1usize;
    let mut base = 0u32;
    // Each pass reads a header byte, so the payload's length bounds the passes.
    while at < bytes.len() {
        let header = bytes[at];
        let mut take = usize::from(header & 0x3f);
        match header >> 6 {
            0 => base = owner,
            1 => {
                at += 1;
                base = owner | at_byte(at)? << 8;
            }
            2 => {
                base = owner | (at_byte(at + 1)? << 16) | (at_byte(at + 2)? << 8);
                at += 2;
            }
            // Kind 3 keeps the last group's bits and carries no ids.
            _ => take = 0,
        }
        at += 1;
        let low = bytes.get(at..at + take).ok_or(Error::Overrun)?;
        for byte in low {
            ids[count] = base | u32::from(*byte);
            count += 1;
        }
        at += take;
    }
    assert_eq!(at, bytes.len(), "stopped exactly on the count");
    assert!(count < bytes.len(), "fewer ids than bytes");
    assert!(ids[..count].iter().all(|id| id & 0xff00_0000 == owner), "every id the owner's");
    Ok(u32::try_from(count).expect("at most 254"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoded(bytes: &[u8]) -> Result<([u32; DECODED_IDS_MAX as usize], u32), Error> {
        let mut ids = [0u32; DECODED_IDS_MAX as usize];
        let count = decode(bytes, &mut ids)?;
        Ok((ids, count))
    }

    /// The three group kinds as `FUN_004bd15a` writes them: middle bits 0 alone, under 0x100 as
    /// one byte after a header with 0x40 added, above as two bytes, high first, after 0x80;
    /// groups in ascending middle bits, ids within a group in selection order. They read back
    /// as the owner's ids in that order.
    #[test]
    fn groups_go_out_by_middle_bits_and_read_back() {
        let owner = 3u32 << 24;
        let selected = [owner | 0x0001_2345, owner | 0x07, owner | 0x0000_0210, owner | 0x05];
        let mut out = [0u8; 256];
        let length = encode(3, &selected, &mut out).unwrap();
        assert_eq!(
            out[..usize::from(length)],
            [3, 2, 0x07, 0x05, 0x41, 0x02, 0x10, 0x81, 0x01, 0x23, 0x45]
        );
        let (ids, count) = decoded(&out[..usize::from(length)]).unwrap();
        assert_eq!(
            ids[..crate::index(count)],
            [selected[1], selected[3], selected[2], selected[0]]
        );
    }

    /// Nothing selected is the owner and 0xff, which reads as no ids; past 63 ids the rest
    /// stay behind, the 63 taken in group order.
    #[test]
    fn the_empty_and_the_full_selection() {
        let mut out = [0u8; 256];
        assert_eq!(encode(2, &[], &mut out), Ok(2));
        assert_eq!(out[..2], [2, 0xff]);
        assert_eq!(decoded(&out[..2]).unwrap().1, 0);
        let mut many = [0u32; 100];
        for (at, id) in many.iter_mut().enumerate() {
            *id = (2 << 24) | u32::try_from(at).unwrap();
        }
        let length = encode(2, &many, &mut out).unwrap();
        assert_eq!(length, 2 + 63, "the owner, one header and 63 ids");
        assert_eq!(out[1], 63, "kind 0, 63 ids");
        let (ids, count) = decoded(&out[..usize::from(length)]).unwrap();
        assert_eq!(count, 63);
        assert_eq!(ids[..63], many[..63]);
        let past = [0; SELECTION_MAX as usize + 1];
        assert_eq!(encode(2, &past, &mut out), Err(Error::Full));
    }

    /// The owner byte is the sender's, whatever the ids' top bytes; a group that runs past the
    /// count, or a payload with no group, is refused rather than read past.
    #[test]
    fn the_owner_is_the_senders_and_overruns_are_refused() {
        let mut out = [0u8; 256];
        let length = encode(5, &[(9 << 24) | 1], &mut out).unwrap();
        assert_eq!(decoded(&out[..usize::from(length)]).unwrap().0[0], (5 << 24) | 1);
        assert_eq!(decoded(&[5, 2, 1]), Err(Error::Overrun), "two ids, one byte");
        assert_eq!(decoded(&[5, 0x41]), Err(Error::Overrun), "middle bits missing");
        assert_eq!(decoded(&[5, 0x81, 1]), Err(Error::Overrun));
        assert_eq!(decoded(&[5]), Err(Error::Empty));
        let kept = decoded(&[5, 0x41, 7, 1, 0xff, 0x01, 9]).unwrap();
        assert_eq!(kept.0[..2], [(5 << 24) | 0x0701, (5 << 24) | 9], "kind 3 carries nothing");
    }
}
