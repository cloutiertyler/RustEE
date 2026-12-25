//! The network save: how the original saves a game over the network (`notes/neoee_host.md`
//! 12,
//! `notes/network_messages.md` 3).
//!
//! - **The host's request.** The save screen's Save (`EEUIESLESaveFile::ProcessEvent` 005d60cd)
//!   in a game under way (`DAT_00918e94` byte 3) outside the scenario editor (`+0x13c` of
//!   `DAT_009197a0`) acts only on the communications server (its slot `+0x10`, with a wait id
//!   at `+0x10` of the layer): it builds an `EEMLoadOrSaveGame` (0x64, constructor 00547e87)
//!   carrying the name and the wait id, and sends it with `NESynchronousServer::SendToAllAndWait`
//!   (15 s, `SendToAllAndWaitThenFlag_005d60ae`). A client's Save does nothing. In the editor or
//!   before the game is under way the screen saves at once (`EEASaveGame::Execute` 00405000).
//! - **The delivery** **[sure]**. `SendToAllAndWait` (lle:10054e7c) only queues the message.
//!   The next `SendCommunicationsTick` (lle:10054ab8) takes it before it builds the tick: it
//!   writes the tick's number into the message (`SetSendToAllAndWaitMessageID`, slot 5 of the
//!   0x64's vtable 008293a0, 004c0a11: `+0x10`), sends it on its own to every slot
//!   (`FUN_10050013` through `FUN_1004feae`, reliably, like a pause), and raises `+0x206`; the
//!   tick that follows grants no physics tick and carries none of the queued inputs, nor does
//!   any until the wait ends. So the request never rides inside a tick.
//! - **The host's own copy** **[sure]**. `FUN_1004feae` sends to every slot but 0xfe over the
//!   wire and hands the message to the host's own client at once (`FUN_1004f4f4`), so the
//!   host executes and saves it exactly as a client does, between the same two ticks, and its
//!   answer goes to its own log.
//! - **The answer's match** **[sure]**. The waited message's slot 9 (004b8754) takes an answer
//!   whose type is 0x9a and whose `+0x10` (the answer's one word) equals the request's `+0x14`.
//! - **Every peer's part.** The message reaches every peer, host included. Its `Execute` (004b876d) for a save, or a load on a peer that is not
//!   the server, queues it on the physics (`FUN_00546f57`: `EEPhysics+0x70`) and logs string
//!   0x77c5 with the name on the chat log. Between ticks, when no tick is granted
//!   (`+0xb8` clear), `EEPhysics::AnswerPendingQueries` (005478bb) saves each queued game
//!   (`SaveGameFromMessage_004b890f`: `data\Saved Games\` and the name, an autosave's
//!   `AutoSave` name and trim when `+0x1e` is set) and answers once with
//!   `EEMLoadOrSaveGameResponse` (0x9a) carrying the last message's wait id (`+0x14`), to the
//!   host (0xfe) from a client, logged by the host itself (`NESynchronousServer::LogResponse`).
//! - **A load request** on the server (`+0x1c` set) logs 0x77c7, loads the named file from
//!   `data\Saved Games\` (`EELoadSavedGameFile`) and logs its own response.
//!
//! This module reads and writes the two messages; the save itself is the caller's.

use crate::original_messages::{self as messages, Fields};

/// The save's message, and its answer.
pub const LOAD_OR_SAVE: u8 = 0x64;
pub const RESPONSE: u8 = 0x9a;
/// How long the host waits for every answer (`SendToAllAndWaitThenFlag_005d60ae`).
pub const WAIT_MILLISECONDS: u32 = 15_000;
/// The chat log's strings: a save (0x77c5, `Execute`'s queueing branch) and a load (0x77c7).
pub const SAVED_STRING: u32 = 0x77c5;
pub const LOADED_STRING: u32 = 0x77c7;
/// Where every peer writes its copy, below the startup directory (`s_data__008a4064`,
/// `s_Saved_Games__008a406c`), and the extension the save screen gives a name
/// (`DAT_00919728`, `notes/saved-games-format.md` 1).
pub const FOLDER: &str = "data\\Saved Games\\";
pub const EXTENSION: &str = ".ees";
/// The longest name a request carries; longer ones are refused at the edge **[port]**.
pub const NAME_BYTES_MAX: u32 = 256;

/// An `EEMLoadOrSaveGame` as `ImportMessage` (004b8698) reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request<'a> {
    /// The sender's network slot.
    pub from_slot: u8,
    /// `+0x1c`: a load rather than a save.
    pub load: bool,
    /// `+0x1d`: `SaveGame`'s (00540aca) third argument, set by an automatic save (00545c14) and a
    /// quick save (00649e2e) and clear from the save screen (005d6215): with it set the save
    /// screen's form is left alone, and with it clear a server closes that form once its copy is
    /// written (`SaveGameFromMessage_004b890f`).
    pub quiet: u8,
    /// `+0x18`: the sender's clock (`TMGetTime`, in milliseconds), `SaveGame`'s second argument,
    /// which `WriteSaveGame` (0054086a) writes as the header's last word (`+0x4ec`). So every
    /// peer's copy carries the same word, by which the lobby's room knows a joiner's copy for
    /// the host's (`original_transfer`).
    pub clock: u32,
    /// `+0x14`: the wait id (the layer's `+0x10` as the host sent it), which the answer echoes.
    pub wait_id: u32,
    /// `+0x1e`: an autosave.
    pub autosave: bool,
    /// `+0x10`: the communications tick the server sent it before
    /// (`SetSendToAllAndWaitMessageID`, 004c0a11); the answer does not echo it.
    pub word_10: u32,
    /// The name, as the string's bytes.
    pub name: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Message(messages::Error),
    /// Not a load or save message.
    Kind,
    /// A name past [`NAME_BYTES_MAX`].
    Name,
}

/// Reads a load or save message.
pub fn read(message: &[u8]) -> Result<Request<'_>, Error> {
    if message.get(1) != Some(&LOAD_OR_SAVE) {
        return Err(Error::Kind);
    }
    let text = messages::decode_text(message).map_err(Error::Message)?;
    let values = text.fields.values();
    let &[load, quiet, wait_id, clock, autosave, word_10] = values else {
        return Err(Error::Kind);
    };
    if text.text.len() > crate::index(NAME_BYTES_MAX) {
        return Err(Error::Name);
    }
    let quiet = u8::try_from(quiet).expect("a byte field");
    let request = Request {
        from_slot: text.fields.from_slot,
        load: load != 0,
        quiet,
        clock,
        wait_id,
        autosave: autosave != 0,
        word_10,
        name: text.text,
    };
    assert_eq!(values.len(), 6, "the six fields of ImportMessage");
    assert!(request.name.len() <= crate::index(NAME_BYTES_MAX), "a bounded name");
    Ok(request)
}

/// Writes `request` as `ExportMessage` (004b85a0) does, for everyone: its size.
pub fn write(request: &Request<'_>, out: &mut [u8]) -> Result<u32, Error> {
    if request.name.len() > crate::index(NAME_BYTES_MAX) {
        return Err(Error::Name);
    }
    let values = [
        u32::from(request.load),
        u32::from(request.quiet),
        request.wait_id,
        request.clock,
        u32::from(request.autosave),
        request.word_10,
    ];
    let fields = Fields::new(LOAD_OR_SAVE, request.from_slot, &values).map_err(Error::Message)?;
    let size = messages::encode_text(&fields, &[], request.name, out).map_err(Error::Message)?;
    assert_eq!(read(&out[..crate::index(size)]), Ok(*request), "reads back");
    assert!(size >= 20 + 6, "the header, fifteen bytes and the string's count and zeros");
    Ok(size)
}

/// The bytes a request takes at most: the 24 of the header and fields, and the name.
pub const REQUEST_BYTES_MAX: u32 = 24 + NAME_BYTES_MAX;

/// A request as the server sends it, with the tick it goes before written in
/// (`SendCommunicationsTick` calling `SetSendToAllAndWaitMessageID`): `message` read, its
/// `+0x10` set to `number`, and written again into `out`. Its size.
pub fn stamped(message: &[u8], number: u32, out: &mut [u8]) -> Result<u32, Error> {
    let request = read(message)?;
    let size = write(&Request { word_10: number, ..request }, out)?;
    assert_eq!(read(&out[..crate::index(size)]).map(|r| r.word_10), Ok(number), "stamped");
    assert_eq!(size as usize, message.len(), "the same size");
    Ok(size)
}

/// The answer a peer sends once its queued games are saved: `EEMLoadOrSaveGameResponse` (0x9a)
/// with the last request's wait id, for the host (0xfe), from `from_slot`. Its size.
pub fn answer(wait_id: u32, from_slot: u8, out: &mut [u8]) -> Result<u32, Error> {
    let mut fields = Fields::new(RESPONSE, from_slot, &[wait_id]).map_err(Error::Message)?;
    fields.for_slot = crate::original_engine::FROM_HOST;
    let size = messages::encode(&fields, out).map_err(Error::Message)?;
    assert_eq!(size, 9, "a header and the wait id");
    assert_eq!(out[1], RESPONSE, "the answer's type");
    Ok(size)
}

/// The wait id an answer (0x9a, as [`answer`] writes it) carries; `None` for any other message.
pub fn read_answer(message: &[u8]) -> Option<u32> {
    if message.len() != 9 || message[1] != RESPONSE {
        return None;
    }
    let id = u32::from_le_bytes([message[5], message[6], message[7], message[8]]);
    assert_eq!(message.len(), 9, "a header and the wait id");
    assert_eq!(message[1], RESPONSE, "an answer");
    Some(id)
}

/// What a peer does with a request (`EEMLoadOrSaveGame::Execute` 004b876d): the server loads
/// a load request unless its `+0x2e` is set; every other request is queued and saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Save,
    Load,
}

/// This peer's part in `request`: `server` is whether it hosts, `held` the layer's `+0x2e`.
pub fn part(request: &Request<'_>, server: bool, held: bool) -> Part {
    let part = if request.load && server && !held { Part::Load } else { Part::Save };
    assert!(part == Part::Save || request.load, "only a load request loads");
    assert!(part == Part::Save || server, "only the server loads");
    part
}

/// The file a request saves to below the startup directory: the folder and its name, which
/// carries the save screen's extension (`SaveGameFromMessage_004b890f`).
pub fn file_name<'a>(request: &Request<'a>) -> (&'static str, &'a [u8]) {
    assert!(request.name.len() <= crate::index(NAME_BYTES_MAX), "checked by read");
    assert!(FOLDER.ends_with('\\'), "a folder");
    (FOLDER, request.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A save request reads back as written, field for field in `ImportMessage`'s order (the
    /// load byte, the quiet byte, the wait id, the clock, the autosave byte,
    /// `+0x10`, the name); a request carries the name, and the answer echoes the wait id to the
    /// host from the peer's slot.
    #[test]
    fn a_save_request_and_its_answer() {
        let request = Request {
            from_slot: 0xfe,
            load: false,
            quiet: 1,
            clock: 0,
            wait_id: 7,
            autosave: false,
            word_10: 0,
            name: b"Saturday.ees",
        };
        let mut out = [0u8; 64];
        let size = write(&request, &mut out).unwrap();
        assert_eq!(size, 20 + 4 + 12 + 2);
        assert_eq!(out[..8], [0, LOAD_OR_SAVE, 0xff, 0xfe, 0, 0, 1, 7]);
        assert_eq!(read(&out[..size as usize]), Ok(request));
        assert_eq!(part(&request, true, false), Part::Save);
        assert_eq!(file_name(&request), (FOLDER, &b"Saturday.ees"[..]));
        let load = Request { load: true, ..request };
        assert_eq!(part(&load, true, false), Part::Load);
        assert_eq!(part(&load, false, false), Part::Save, "a client queues even a load");
        assert_eq!(part(&load, true, true), Part::Save);
        let size = answer(7, 2, &mut out).unwrap();
        assert_eq!(out[..size as usize], [0, RESPONSE, 0xfe, 2, 0, 7, 0, 0, 0]);
        assert_eq!(read(&out[..9]), Err(Error::Kind));
    }

    /// A name longer than the bound is refused both ways, and a short message is an error.
    #[test]
    fn long_names_and_short_messages_are_refused() {
        let long = [b'a'; NAME_BYTES_MAX as usize + 1];
        let request = Request {
            from_slot: 0xfe,
            load: false,
            quiet: 0,
            clock: 0,
            wait_id: 1,
            autosave: true,
            word_10: 3,
            name: &long,
        };
        let mut out = [0u8; 512];
        assert_eq!(write(&request, &mut out), Err(Error::Name));
        let short = Request { name: b"x", ..request };
        let size = write(&short, &mut out).unwrap() as usize;
        assert!(matches!(read(&out[..size - 1]), Err(Error::Message(_))));
    }
}
