//! The room's game file in play (`lockstep::original_transfer`, `notes/network_transport.md`
//! 3d): the host serves the scenario it chose on its file-transfer port; a joiner told of a file
//! looks for it in its saved-games folder (`EELobbyFn2988E9` 0067f1e5, whatever the file's
//! kind), downloads it when its copy differs, and its row's download percent reaches the host.
//! Until the file is here the joiner may not say it is ready (0067908f).

use super::*;
use lan::transfer::{Download, Progress, Server};
use lockstep::original_transfer::{FileInfo, Start, Transfer};

/// A joiner's transfer: the decisions, and the connection while one runs.
#[derive(Debug)]
pub(super) struct Fetch {
    pub(super) transfer: Transfer,
    pub(super) download: Option<Download>,
}

/// A file as the room compares it (`EELobbyGetSavedGameInfo` 0067e829): its size when it opens,
/// and the header's word when its header reads; zero for what is missing.
fn local_info(path: &std::path::Path) -> FileInfo {
    let size = std::fs::metadata(path).ok().filter(std::fs::Metadata::is_file).map(|m| m.len());
    let Some(size) = size.and_then(|s| u32::try_from(s).ok()) else { return FileInfo::default() };
    let checksum = modals::lobby_file(path).map_or(0, |file| file.checksum);
    let info = FileInfo { size, checksum };
    assert_eq!(info.size, size, "the length read");
    assert!(info.checksum == 0 || info.size > 4, "a header holds the word");
    info
}

/// The file a room names as a name in the download folder: its last component alone, so a
/// name with folders in it never writes outside `folder` **[port]**.
fn download_path(folder: &std::path::Path, name: &[u8]) -> Option<std::path::PathBuf> {
    let name = lan::narrow(name);
    // Checked on the whole name: on Windows `file_name` splits at a backslash itself, which
    // would turn a drive path into its last component instead of refusing it.
    if name.contains(['\\', ':']) {
        return None;
    }
    let leaf = std::path::Path::new(&name).file_name()?.to_str()?.to_owned();
    if !crate::saves::portable(&leaf) || leaf == ".." {
        return None;
    }
    let path = folder.join(&leaf);
    assert!(path.starts_with(folder), "inside the folder");
    assert!(!leaf.is_empty(), "a name");
    Some(path)
}

/// What the room takes from a saved game's header (`EELobbyLoadSavedGame` 0067e901 reads it
/// with `EEPSaveGameHeader::LoadFromFile`): the first eight player blocks and the options, the
/// header's words in their file order (`scenario::header::GameOptions::words`).
pub(super) fn saved_game_of<'a>(
    options: &scenario::header::GameOptions<'a>,
) -> lockstep::original_room::saved::SavedGame<'a> {
    use lockstep::original_room::saved::{SavedGame, SavedPlayer};
    let players: [SavedPlayer<'a>; 8] = core::array::from_fn(|index| {
        let block = &options.players[index];
        let [_, colour, team, citizens] = block.words;
        SavedPlayer { kind: block.word_0, name: block.name, colour, team, citizens }
    });
    let (words, flags) = (options.words, options.flags);
    let saved = SavedGame {
        players,
        map_size: words[3],
        resources: words[6],
        starting_epoch: words[4],
        ending_epoch: words[5],
        variant: words[2],
        difficulty: words[9],
        speed: words[0],
        unit_limit: words[7],
        wonders: words[8],
        reveal: flags[3] != 0,
        custom_civilizations: flags[6] != 0,
        lock_teams: flags[1] != 0,
        lock_speed: flags[2] != 0,
        victory: flags[0] != 0,
    };
    assert_eq!(saved.players[0].name, options.players[0].name, "the first block's name");
    assert_eq!(saved.unit_limit, options.words[7], "the population limit, word 7");
    saved
}

impl LanSession {
    /// The host chose `path`: serve it on the transfer port, and say which port the room's
    /// file names (`SetGameFile` 00678cdf serves when hosting). A failure to listen is
    /// noted and the room still names the configured port, as the original ignores it.
    pub(super) fn serve_file(&mut self, path: &std::path::Path) -> u16 {
        self.serving = None;
        match Server::serve(self.transfer_port, path) {
            Ok(server) => {
                let port = server.port();
                self.serving = Some(server);
                port
            }
            Err(error) => {
                self.note(&format!("the file is not served: {error}"));
                assert!(self.serving.is_none(), "nothing serves");
                self.transfer_port
            }
        }
    }

    /// A joiner's room named its game file, in the join reply or a whole state: start the
    /// transfer (`StartTransfer` 00678fe0), dropping any running one.
    pub(super) fn start_fetch(&mut self) {
        self.fetch = None;
        let now = self.transfer_ms();
        let Network::Joined { lobby, guest, address } = &mut self.network else { return };
        let Some(file) = guest.room().file().copied() else { return };
        let Some(path) = download_path(&self.downloads, file.name()) else {
            self.note("the host's game file has a name this machine cannot use");
            return;
        };
        let mut transfer = Transfer::new(FileInfo { size: file.size, checksum: file.checksum });
        let local = local_info(&path);
        let start =
            guest.with_room(|room, sink| transfer.start(room, local, now, sink), lobby.as_mut());
        let mut fetch = Fetch { transfer, download: None };
        let mut failed = None;
        if start == Ok(Start::Download) {
            match Download::start(SocketAddr::new(address.ip(), file.port), &path) {
                Ok(download) => fetch.download = Some(download),
                Err(error) => {
                    let _ = guest.with_room(
                        |room, sink| fetch.transfer.finished(room, false, sink),
                        lobby.as_mut(),
                    );
                    failed = Some(error);
                }
            }
        }
        assert!(fetch.download.is_none() || fetch.transfer.downloading(), "one runs");
        assert!(failed.is_none() || fetch.download.is_none(), "a failed one does not run");
        self.fetch = Some(fetch);
        if let Some(error) = failed {
            self.not_fetched(&error);
        }
    }

    /// Moves the host's file and the joiner's download along; a download's progress and end
    /// reach the room.
    pub(super) fn poll_files(&mut self) {
        if let Some(server) = &mut self.serving {
            server.poll();
        }
        let now = self.transfer_ms();
        let Network::Joined { lobby, guest, .. } = &mut self.network else { return };
        let Some(fetch) = &mut self.fetch else { return };
        let Some(download) = &mut fetch.download else { return };
        let transfer = &mut fetch.transfer;
        let (succeeded, said) = match download.poll() {
            Progress::Running(received) => {
                let _ = guest.with_room(
                    |room, sink| transfer.progress(room, received, now, sink),
                    lobby.as_mut(),
                );
                return;
            }
            Progress::Done(received) => (true, format!("the game file arrived ({received} bytes)")),
            Progress::Failed(error) => (false, format!("the game file did not arrive: {error}")),
        };
        let _ =
            guest.with_room(|room, sink| transfer.finished(room, succeeded, sink), lobby.as_mut());
        fetch.download = None;
        assert!(!fetch.transfer.downloading(), "over");
        if succeeded {
            self.note(&said);
        } else {
            self.not_fetched(&said);
        }
    }

    /// The room's file did not reach this joiner: everyone in the room reads it, the host
    /// first of all, who otherwise only sees a person who never gets ready **[port]**.
    fn not_fetched(&mut self, why: &str) {
        self.note(why);
        self.say("I did not get the game file. I need to leave the room and join it again.");
        assert!(self.fetch.as_ref().is_none_or(|f| f.download.is_none()), "none runs");
        assert!(!why.is_empty(), "a reason");
    }

    /// Milliseconds on the transfer's clock (`GetTickCount`'s part in 00678377).
    fn transfer_ms(&self) -> u64 {
        let ms = u64::try_from(self.clock.elapsed().as_millis()).unwrap_or(u64::MAX);
        assert!(ms < u64::MAX / 2, "a session's lifetime");
        ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A room's file name lands in the download folder by its last component only: folders,
    /// drive letters and parent steps in a hostile name never leave it.
    #[test]
    fn names_stay_in_the_download_folder() {
        let folder = std::path::Path::new("/tmp/downloads");
        let path = |name: &str| download_path(folder, &lan::wide(name));
        assert_eq!(path("Waterloo.scn"), Some(folder.join("Waterloo.scn")));
        assert_eq!(path("../../etc/passwd"), Some(folder.join("passwd")));
        assert_eq!(path("C:\\Windows\\x.scn"), None);
        assert_eq!(path(".."), None);
        assert_eq!(path("who?.ees"), None, "Windows cannot write it");
        assert_eq!(path("CON.scn"), None, "a device, not a file");
        assert_eq!(path(""), None);
    }

    /// A missing file is all zero; an unreadable header gives its size and no word.
    #[test]
    fn local_copies_are_compared_by_size_and_word() {
        let folder = std::env::temp_dir().join(format!("app-files-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(local_info(&folder.join("none.scn")), FileInfo::default());
        let junk = folder.join("junk.scn");
        std::fs::write(&junk, [7u8; 100]).unwrap();
        assert_eq!(local_info(&junk), FileInfo { size: 100, checksum: 0 });
        let _ = std::fs::remove_dir_all(&folder);
    }
}
