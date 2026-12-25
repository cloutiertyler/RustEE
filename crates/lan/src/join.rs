//! A joiner's lobby connection to a host's TCP 33336, read without blocking and handed frame
//! by frame to the joiner's state machine (`lockstep::original_won_join::LanGuest`). `cargo lan
//! won-join` and the app's LAN screen join through it.
//!
//! The joiner's state machine keeps ids; the names and chat lines the screen shows are read
//! here from the same frames: the join reply's list, each client joined, each chat relay.

use crate::narrow;
use lockstep::original_won::{self, Message, Outbox, next_frame};
use lockstep::original_won_join::{LanGuest, Notice};
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

/// How long a connection attempt waits.
const CONNECT_WAIT: Duration = Duration::from_secs(5);
const FRAMES_PER_PUMP: u32 = 64;

/// What one frame told the joiner: the state machine's notice, a chat line's sender and text
/// when it was one, and why the joiner dropped it when it did not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    pub notice: Notice,
    pub chat: Option<crate::Line>,
    pub dropped: Option<String>,
}

/// The lobby connection: its stream, the bytes not yet a whole frame, and the clients' names.
#[derive(Debug)]
pub struct Lobby {
    stream: TcpStream,
    pending: Vec<u8>,
    /// When this client last sent: after `KEEP_ALIVE_SECONDS` of silence it sends a
    /// keep-alive, as the original's lobby timer does (007cb660), or the host closes it.
    sent: Instant,
    /// Every client's name by id, as the join reply and each "joined" give them.
    pub names: BTreeMap<u16, String>,
    /// Where every frame is written down as it travels, a line each: `<` from the host or `>` to
    /// it, then the frame's bytes. None unless somebody studies a host's lobby.
    pub log: Option<std::fs::File>,
}

impl Outbox for Lobby {
    fn send(&mut self, _: u32, frame: &[u8]) {
        assert!(frame.len() >= 3, "a whole frame: its length and its type");
        assert!(frame.len() <= original_won::FRAME_BYTES_MAX as usize, "a frame the host reads");
        // A failed write shows as the connection closing on its next read.
        let _ = self.stream.write_all(frame);
        self.write_down('>', frame);
        self.sent = Instant::now();
    }
}

impl Lobby {
    /// Connects to the lobby at `address`.
    pub fn connect(address: SocketAddr) -> Result<Lobby, String> {
        let stream = TcpStream::connect_timeout(&address, CONNECT_WAIT)
            .map_err(|e| format!("the lobby at {address}: {e}"))?;
        stream.set_nonblocking(true).map_err(|e| e.to_string())?;
        let _ = stream.set_nodelay(true);
        let (pending, names, log) = (Vec::new(), BTreeMap::new(), None);
        let lobby = Lobby { stream, pending, sent: Instant::now(), names, log };
        assert!(lobby.pending.is_empty(), "nothing read");
        assert_eq!(lobby.stream.peer_addr().ok(), Some(address), "connected there");
        Ok(lobby)
    }

    /// Sends a keep-alive when quiet for 120 s, reads what arrived and hands each whole frame
    /// to the joiner. What each frame told it, in order; an error when the host closed the
    /// connection or it broke.
    pub fn pump(&mut self, lan: &mut LanGuest<'_>) -> Result<Vec<Heard>, String> {
        let quiet = Duration::from_secs(u64::from(original_won::KEEP_ALIVE_SECONDS));
        if self.sent.elapsed() >= quiet {
            let mut frame = [0u8; 8];
            let length = original_won::encode(&Message::KeepAlive, &mut frame)
                .map_err(|e| format!("{e:?}"))?;
            assert_eq!(length, 3, "the length and the type alone");
            self.send(0, &frame[..length as usize]);
        }
        let mut chunk = [0u8; 2048];
        match self.stream.read(&mut chunk) {
            Ok(0) => return Err("the host closed the lobby connection".to_owned()),
            Ok(length) => self.pending.extend_from_slice(&chunk[..length]),
            Err(e) if e.kind() == ErrorKind::WouldBlock => {}
            Err(e) => return Err(format!("the lobby: {e}")),
        }
        let mut heard = Vec::new();
        for _ in 0..FRAMES_PER_PUMP {
            let Some(frame) = next_frame(&self.pending).map_err(|e| format!("{e:?}"))? else {
                break;
            };
            let (kind, body, used) = (frame.kind, frame.body.to_vec(), frame.length as usize);
            let whole: Vec<u8> = self.pending.drain(..used).collect();
            self.write_down('<', &whole);
            let chat = self.read_names(kind, &body);
            heard.push(match lan.receive(kind, &body, self) {
                Ok(notice) => Heard { notice, chat, dropped: None },
                Err(e) => {
                    let dropped = Some(format!("a frame of type {kind}: {e:?}"));
                    Heard { notice: Notice::None, chat: None, dropped }
                }
            });
        }
        assert!(heard.len() <= FRAMES_PER_PUMP as usize, "bounded");
        assert!(self.pending.len() < 1 << 20, "frames are taken as they complete");
        Ok(heard)
    }

    /// One frame into the log, when there is one; a log that cannot be written ends.
    fn write_down(&mut self, way: char, frame: &[u8]) {
        assert!(frame.len() >= 3, "a whole frame");
        assert!(way == '<' || way == '>', "from the host or to it");
        let Some(log) = self.log.as_mut() else { return };
        let bytes: String = frame.iter().map(|byte| format!("{byte:02x}")).collect();
        if writeln!(log, "{way} {bytes}").is_err() {
            self.log = None;
        }
    }

    /// The names a frame gives, kept; a chat relay as a line.
    fn read_names(&mut self, kind: u8, body: &[u8]) -> Option<crate::Line> {
        assert!(body.len() < original_won::FRAME_BYTES_MAX as usize, "a frame's body");
        assert!(self.names.len() <= original_won::CLIENTS_MAX as usize * 4, "bounded");
        match original_won::decode(kind, body).ok()? {
            Message::JoinReply { clients, .. } => {
                for index in 0..clients.count.min(64) {
                    if let Some((id, name)) = clients.get(index) {
                        self.names.insert(id, narrow(name));
                    }
                }
                None
            }
            Message::ClientJoined { id, name } => {
                self.names.insert(id, narrow(name));
                None
            }
            Message::ClientLeft { id } => {
                self.names.remove(&id);
                None
            }
            Message::ChatRelay { flags, sender, text, target } => {
                assert!(text.len() < body.len(), "a part of the frame");
                Some(crate::Line { sender, flags, target, text: narrow(text) })
            }
            _ => None,
        }
    }
}
