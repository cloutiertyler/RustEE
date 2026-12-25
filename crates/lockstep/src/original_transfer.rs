//! The room's game file between machines, as `EELobbyFileTransfer` and `EELobbyGame`'s file
//! functions move it (`notes/network_transport.md` 3d): the host serves the scenario or saved
//! game it chose on its file-transfer port, a joiner whose own copy differs downloads it, and
//! the joiner's download percent (its slot's option 5) goes to the host as the room's 0x66.
//!
//! The protocol is the plainest there is **[sure]**. The host listens on TCP (`Serve` 006783e2,
//! the lobby's `EEFileTransferPort`, 33335, or 0x22b9 without a lobby, 0067c5b2) and to every
//! connection it accepts sends the file's bytes as they are, read 0x2000 at a time
//! (`OnClientAccepted` 0067828b, `SendFileOp` 00677e65, `ReadChunk` 00677f6f, `Continue`
//! 00677fec), then closes. No header, no length, no checksum: the joiner knows the size from
//! the room's state (00678e2e) and writes what it receives to its file (`Download` 00678552).
//! This module is the decisions: whether the file is here, when the progress is reported and
//! what percent; the sockets and files are the edge's (`lan::transfer`).

use crate::original_room::{DOWNLOAD, Room, Sink};

/// The bytes `SendFileOp` reads from the file and sends at once (its buffer, 00677e65).
pub const CHUNK_BYTES: u32 = 0x2000;
/// The progress reaches the room at most once in this time (`OnProgress` 00678377: `999 <
/// GetTickCount() - last`).
pub const PROGRESS_INTERVAL_MS: u64 = 1000;
/// The folder below the game's `Data` a downloaded file goes to, whatever its kind
/// (`EELobbyFn2988E9` 0067f1e5: `data\` then `Saved Games\`, then the file's name) **[sure]**.
pub const DOWNLOAD_FOLDER: &str = "Saved Games";

const _: () = assert!(CHUNK_BYTES.is_power_of_two(), "a buffer's size");
const _: () = assert!(PROGRESS_INTERVAL_MS == 999 + 1, "strictly more than 999 ms");

/// A file as the room compares it: its size and the checksum word its saved-game header holds
/// (`EELobbyGetSavedGameInfo` 0067e829). A file that is not there is all zero (`SetPath`
/// 0067817b clears both before reading).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileInfo {
    pub size: u32,
    pub checksum: u32,
}

/// What a joiner does when the room names a file (`EELobbyGame::StartTransfer` 00678fe0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// The host serves its own file and fetches nothing.
    Host,
    /// The file is here: its row says 100.
    Here,
    /// The file must be fetched: its row says 0 and the download starts.
    Download,
}

/// A transfer's state on one machine (`EELobbyFileTransfer`, 0x68 bytes): the file the room
/// names (`+0x34`, `+0x38`), the local copy's (`+0x28`, `+0x2c`), whether a download runs, and
/// when the progress was last reported (`+0x64`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Transfer {
    expected: FileInfo,
    local: FileInfo,
    downloading: bool,
    reported_ms: u64,
}

impl Transfer {
    /// The file the room names (`SetFileInfo` 006781c2, from `SetGameFile` 00678cdf).
    pub fn new(expected: FileInfo) -> Transfer {
        let transfer = Transfer { expected, ..Transfer::default() };
        assert!(!transfer.downloading, "nothing fetched yet");
        assert_eq!(transfer.local, FileInfo::default(), "the local copy not read yet");
        transfer
    }

    /// The file the room names.
    pub fn expected(&self) -> FileInfo {
        assert!(!self.downloading || self.expected != self.local, "a download is of a new file");
        self.expected
    }

    /// The local copy as read from the download folder (`SetPath` 0067817b): zero when absent.
    pub fn set_local(&mut self, local: FileInfo) {
        assert!(!self.downloading, "the copy is read between downloads");
        self.local = local;
        assert_eq!(self.local, local, "kept");
    }

    /// The local copy is the room's file: the same size and checksum word (`IsFileHere`
    /// 00678232). An empty file named by an empty room matches a missing one, as there.
    pub fn is_file_here(&self) -> bool {
        let here = self.expected == self.local;
        assert!(!here || self.expected.size == self.local.size, "the sizes agree");
        assert!(!here || self.expected.checksum == self.local.checksum, "the words agree");
        here
    }

    /// A download runs.
    pub fn downloading(&self) -> bool {
        assert!(!self.downloading || !self.is_file_here(), "only a missing file is fetched");
        self.downloading
    }

    /// A game state named the file at a joiner (`StartTransfer` 00678fe0, after `ReadGameFile`
    /// 00678e90 set it): any download in progress is dropped (`CloseClients`), the local copy
    /// is read again (`local`), and the room's flag and the joiner's row say whether it is
    /// here: 100, or 0 and the download starts (`Download` 00678552), its progress clock set to
    /// `now_ms`. The row's change goes to the host as 0x66 (`ChangePlayerOption`, through
    /// 00678fc6). The host never fetches.
    pub fn start(
        &mut self,
        room: &mut Room,
        local: FileInfo,
        now_ms: u64,
        sink: &mut dyn Sink,
    ) -> Start {
        if room.host() {
            return Start::Host;
        }
        self.downloading = false;
        self.set_local(local);
        let here = self.is_file_here();
        let percent = room.start_transfer(here).expect("a joiner's room");
        self.report(room, percent, sink);
        if here {
            assert!(room.file_here, "the room knows");
            return Start::Here;
        }
        self.downloading = true;
        self.reported_ms = now_ms;
        assert!(!room.file_here, "not yet");
        assert_eq!(percent, 0, "nothing yet");
        Start::Download
    }

    /// `received` bytes have arrived by `now_ms` (`OnProgress` 00678377): more than 999 ms
    /// after the last report, the percent of the room's size goes to the row
    /// (`UpdateTransferProgress` 00678f88, `Room::transfer_progress`). Returns the percent
    /// reported, if any.
    pub fn progress(
        &mut self,
        room: &mut Room,
        received: u32,
        now_ms: u64,
        sink: &mut dyn Sink,
    ) -> Option<u8> {
        if !self.downloading || now_ms.saturating_sub(self.reported_ms) < PROGRESS_INTERVAL_MS {
            return None;
        }
        self.reported_ms = now_ms;
        let percent = room.transfer_progress(received, self.expected.size);
        self.report(room, percent, sink);
        assert!(percent <= 100, "a percent");
        assert!(percent < 100 || room.file_here, "done only with the file here");
        Some(percent)
    }

    /// The download ended (`OnFileReceived` 006783b5): when it succeeded (the connection
    /// closed after the bytes), the room's size is reported as received, so the row says 100
    /// and the file is here, without reading the file again; a failure reports nothing and
    /// leaves the row where it was. Returns whether it succeeded.
    pub fn finished(&mut self, room: &mut Room, succeeded: bool, sink: &mut dyn Sink) -> bool {
        if !self.downloading {
            return false;
        }
        self.downloading = false;
        if !succeeded {
            assert!(!self.downloading, "over");
            return false;
        }
        let percent = room.transfer_progress(self.expected.size, self.expected.size);
        self.report(room, percent, sink);
        self.local = self.expected;
        assert_eq!(percent, 100, "the whole file");
        assert!(room.file_here, "the room may be readied");
        true
    }

    /// The joiner's own row's option 5 becomes `percent` (00678fc6): a request to the host.
    fn report(&self, room: &Room, percent: u8, sink: &mut dyn Sink) {
        assert!(percent <= 100, "a percent");
        assert!(!room.host(), "a joiner reports to its host");
        if let Some(own) = room.own() {
            room.change_player_option(own, DOWNLOAD, percent, sink);
        }
    }
}

/// How many chunks the host sends for a file of `size` bytes: `ReadChunk` reads 0x2000 at a
/// time until a read returns nothing, so the last chunk is short (or there is none past a
/// whole one).
pub fn chunks(size: u32) -> u32 {
    let count = size.div_ceil(CHUNK_BYTES);
    assert!(u64::from(count) * u64::from(CHUNK_BYTES) >= u64::from(size), "every byte sent");
    assert!(count == 0 || (count - 1) * CHUNK_BYTES < size, "no empty chunk");
    count
}

#[cfg(test)]
mod tests;
