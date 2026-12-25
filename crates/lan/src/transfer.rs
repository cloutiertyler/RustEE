//! The room's game file over TCP (`lockstep::original_transfer`, `notes/network_transport.md`
//! 3d): the host's server, which sends the file it chose to every connection as it is, 0x2000
//! bytes at a time, then closes; and a joiner's download, which writes what arrives to its
//! file until the host closes. Neither blocks: the screen polls them every frame.

use lockstep::original_transfer::CHUNK_BYTES;
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Connections one server feeds at once; more wait in the listener's backlog.
const CLIENTS_MAX: usize = 16;
/// Chunks one poll moves for each connection, so a frame never waits on a large file.
const CHUNKS_PER_POLL: u32 = 32;
/// How long a joiner's connection attempt waits.
const CONNECT_WAIT: Duration = Duration::from_secs(5);
const CHUNK: usize = CHUNK_BYTES as usize;

/// One connection being sent the file: the bytes read and not yet written.
#[derive(Debug)]
struct Sending {
    stream: TcpStream,
    file: File,
    chunk: Vec<u8>,
    at: usize,
}

impl Sending {
    /// Moves what the socket takes; returns whether the connection is still open.
    fn pump(&mut self) -> bool {
        for _ in 0..CHUNKS_PER_POLL {
            if self.at == self.chunk.len() {
                // `ReadChunk` (00677f6f): the next 0x2000 bytes; none left ends the send.
                self.chunk.resize(CHUNK, 0);
                let read = self.file.read(&mut self.chunk).unwrap_or(0);
                self.chunk.truncate(read);
                self.at = 0;
                if read == 0 {
                    let _ = self.stream.shutdown(std::net::Shutdown::Both);
                    return false;
                }
            }
            match self.stream.write(&self.chunk[self.at..]) {
                Ok(0) => return false,
                Ok(written) => self.at += written,
                Err(e) if e.kind() == ErrorKind::WouldBlock => return true,
                Err(_) => return false,
            }
        }
        assert!(self.at <= self.chunk.len(), "within the chunk");
        assert!(self.chunk.len() <= CHUNK, "a chunk at most");
        true
    }
}

/// The host's file server (`EELobbyFileTransfer::Serve` 006783e2): a listener on the room's
/// file-transfer port and the connections it is sending to. Dropping it stops serving and
/// closes them (`StopServing` 006784f7, `CloseClients` 00678519).
#[derive(Debug)]
pub struct Server {
    listener: TcpListener,
    path: PathBuf,
    sending: Vec<Sending>,
    /// Connections sent the whole file.
    pub served: u32,
}

impl Server {
    /// Serves `path` on TCP `port` of every interface (0 for any free port, as tests use).
    pub fn serve(port: u16, path: &Path) -> Result<Server, String> {
        File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port))
            .map_err(|e| format!("the file-transfer port {port}: {e}"))?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let server = Server { listener, path: path.to_owned(), sending: Vec::new(), served: 0 };
        assert!(port == 0 || server.port() == port, "the port asked for");
        assert!(server.sending.is_empty(), "nobody yet");
        Ok(server)
    }

    /// The port it listens on, on every interface.
    pub fn port(&self) -> u16 {
        let address = self.listener.local_addr().ok();
        assert!(address.is_none_or(|a| a.ip().is_unspecified()), "every interface");
        let port = address.map_or(0, |a| a.port());
        assert!(port != 0, "a bound listener has a port");
        port
    }

    /// Accepts new connections (`OnClientAccepted` 0067828b: each gets the file from its
    /// start) and moves bytes to every open one.
    pub fn poll(&mut self) {
        while self.sending.len() < CLIENTS_MAX {
            let Ok((stream, _)) = self.listener.accept() else { break };
            let Ok(file) = File::open(&self.path) else { break };
            if stream.set_nonblocking(true).is_err() {
                continue;
            }
            self.sending.push(Sending { stream, file, chunk: Vec::new(), at: 0 });
        }
        let before = self.sending.len();
        self.sending.retain_mut(Sending::pump);
        let finished = u32::try_from(before - self.sending.len()).expect("a few");
        self.served += finished;
        assert!(self.sending.len() <= CLIENTS_MAX, "bounded");
        assert!(self.sending.len() <= before, "none added by pumping");
    }

    /// Connections still being sent to.
    pub fn sending(&self) -> usize {
        assert!(self.sending.len() <= CLIENTS_MAX, "bounded");
        self.sending.len()
    }
}

/// How a download stands after a poll.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Bytes received so far.
    Running(u32),
    /// The host closed after this many bytes: the file is written.
    Done(u32),
    /// The connection or the file failed.
    Failed(String),
}

/// A joiner's download (`EELobbyFileTransfer::Download` 00678552): a connection to the host's
/// file port and the file it writes, at the room's download folder under the file's name.
#[derive(Debug)]
pub struct Download {
    stream: TcpStream,
    file: File,
    received: u32,
}

impl Download {
    /// Connects to `address` and creates `path` (its folder too) to receive into.
    pub fn start(address: SocketAddr, path: &Path) -> Result<Download, String> {
        let stream = TcpStream::connect_timeout(&address, CONNECT_WAIT)
            .map_err(|e| format!("the host's file at {address}: {e}"))?;
        stream.set_nonblocking(true).map_err(|e| e.to_string())?;
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        }
        let file = File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let download = Download { stream, file, received: 0 };
        assert_eq!(download.received, 0, "nothing yet");
        assert!(address.port() != 0, "a port to reach");
        Ok(download)
    }

    /// Reads what has arrived into the file.
    pub fn poll(&mut self) -> Progress {
        let before = self.received;
        let mut chunk = [0u8; CHUNK];
        for _ in 0..CHUNKS_PER_POLL {
            match self.stream.read(&mut chunk) {
                Ok(0) => {
                    return match self.file.flush() {
                        Ok(()) => Progress::Done(self.received),
                        Err(e) => Progress::Failed(e.to_string()),
                    };
                }
                Ok(read) => {
                    if let Err(e) = self.file.write_all(&chunk[..read]) {
                        return Progress::Failed(e.to_string());
                    }
                    let read = u32::try_from(read).expect("a chunk");
                    let Some(total) = self.received.checked_add(read) else {
                        return Progress::Failed("a file past 4 GiB".to_owned());
                    };
                    self.received = total;
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) => return Progress::Failed(e.to_string()),
            }
        }
        assert!(self.received >= before, "bytes only add up");
        Progress::Running(self.received)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn scratch(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("lan-transfer-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// Polls the server and the downloads until every download ends or ten seconds pass.
    fn run(server: &mut Server, downloads: &mut [Download]) -> Vec<Progress> {
        let start = Instant::now();
        let mut ends = vec![None; downloads.len()];
        while ends.iter().any(Option::is_none) && start.elapsed() < Duration::from_secs(10) {
            server.poll();
            for (download, end) in downloads.iter_mut().zip(&mut ends) {
                if end.is_none() {
                    match download.poll() {
                        Progress::Running(_) => {}
                        other => *end = Some(other),
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        ends.into_iter().map(|e| e.unwrap_or(Progress::Failed("timed out".to_owned()))).collect()
    }

    /// The host sends the file as it is to every joiner that connects, over loopback on a free
    /// port: two downloads at once of a file of several chunks and a short last one arrive
    /// byte for byte, with nothing before or after them; an empty file arrives empty.
    #[test]
    fn every_joiner_gets_the_file_byte_for_byte() {
        let folder = scratch("bytes");
        let source = folder.join("host.scn");
        let bytes: Vec<u8> =
            (0..(5 * CHUNK + 123)).map(|i| u8::try_from(i * 7 % 251).unwrap()).collect();
        std::fs::write(&source, &bytes).unwrap();
        let mut server = Server::serve(0, &source).unwrap();
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, server.port()));
        let targets = [folder.join("a/Saved Games/one.scn"), folder.join("b/two.scn")];
        let mut downloads: Vec<Download> =
            targets.iter().map(|t| Download::start(address, t).unwrap()).collect();
        let ends = run(&mut server, &mut downloads);
        let size = u32::try_from(bytes.len()).unwrap();
        assert_eq!(ends, [Progress::Done(size), Progress::Done(size)]);
        for target in &targets {
            assert_eq!(std::fs::read(target).unwrap(), bytes);
        }
        assert_eq!(server.served, 2);
        assert_eq!(server.sending(), 0, "both closed");

        std::fs::write(&source, []).unwrap();
        let mut server = Server::serve(0, &source).unwrap();
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, server.port()));
        let mut downloads = [Download::start(address, &targets[0]).unwrap()];
        assert_eq!(run(&mut server, &mut downloads), [Progress::Done(0)]);
        assert_eq!(std::fs::read(&targets[0]).unwrap(), b"");
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A missing file is not served, and a joiner with nobody listening fails to start.
    #[test]
    fn nothing_to_serve_or_nobody_serving_fails() {
        let folder = scratch("fails");
        assert!(Server::serve(0, &folder.join("missing.scn")).is_err());
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        assert!(Download::start(address, &folder.join("x.scn")).is_err());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
