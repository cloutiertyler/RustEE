//! A hosted WON LAN lobby: the game listed on UDP 8585, pings answered on UDP 33336, joiners'
//! connections accepted on TCP 33336 and every whole frame handed to the host's state machine
//! (`lockstep::original_won::LanHost`). `cargo lan won-host`, `cargo lan won-serve`, `cargo
//! parity host --won` and the app's LAN screen host through it.
//!
//! The lobby timer (007cb7a0, its handler 007cb660) runs here on `time()`'s seconds: every
//! frame stamps its client, and a client silent for more than 300 s is closed and leaves, as
//! the original's host closes it (a client sends a keep-alive after 120 s quiet).

use crate::{bind_udp, hex_bytes, narrow, seconds_now};
use lockstep::original::{
    self, Broadcast, LOBBY_DATAGRAM_BYTES_MAX, read_broadcast, write_broadcast,
};
use lockstep::original_won::{self, FRAME_BYTES_MAX, LanHost, Message, Notice, Outbox, next_frame};
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

/// The host's "still here" period (007d0520).
const ALIVE_PERIOD: Duration = Duration::from_secs(15);
/// The most connections a lobby keeps, and loop bounds.
const CONNECTIONS_MAX: usize = 16;
const DATAGRAMS_PER_POLL: u32 = 64;
const FRAMES_PER_READ: u32 = 64;
/// Chat lines kept for the screen until it takes them.
const CHAT_KEPT_MAX: usize = 256;

/// A lobby connection: its stream, the peer's address and the bytes not yet a whole frame.
type Connection = (TcpStream, [u8; 4], Vec<u8>);

/// The lobby's sockets and connections.
struct Lobby {
    broadcast: UdpSocket,
    pings: UdpSocket,
    listener: TcpListener,
    connections: Vec<Option<Connection>>,
}

impl Outbox for Lobby {
    fn send(&mut self, connection: u32, frame: &[u8]) {
        assert!(frame.len() >= 3, "a whole frame: its length and its type");
        assert!(frame.len() <= FRAME_BYTES_MAX as usize, "a frame the lobby reads");
        let Some(Some((stream, _, _))) = self.connections.get_mut(connection as usize) else {
            return;
        };
        // A failed write shows as the connection closing on its next read.
        let _ = stream.write_all(frame);
    }
}

/// A hosted WON LAN lobby: its sockets and connections, and the host's state machine.
pub struct WonLobby {
    lobby: Lobby,
    pub host: LanHost,
    /// Hosted from the Direct Connect page: a game of type 3, which broadcasts nothing and
    /// answers only the pings of that page (007cf780 lets only type 1 announce itself,
    /// 007d1820 answers only the host's own type).
    pub direct: bool,
    /// The address the game gives out, which a LAN game's joiners share the network of.
    address: [u8; 4],
    alive_at: Instant,
    /// The chat lines heard since the screen last took them.
    chat: Vec<crate::Line>,
    ports: crate::Ports,
    /// Each seated client's connection, as the joins were heard.
    seated: Vec<(u16, u32)>,
    /// The system refused the last "still here" ([`crate::refused`]): nobody finds the game.
    pub refused: bool,
    /// The networks told besides the one the system prefers ([`crate::networks`]).
    pub networks: Vec<crate::networks::Network>,
    /// When the lobby opened, while nothing has come in from anyone ([`WonLobby::unheard`]).
    unheard_since: Option<Instant>,
}

impl std::fmt::Debug for WonLobby {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let open = self.lobby.connections.iter().flatten().count();
        assert!(open <= CONNECTIONS_MAX, "bounded");
        f.debug_struct("WonLobby").field("connections", &open).finish_non_exhaustive()
    }
}

impl WonLobby {
    /// Opens the lobby's ports for a game named `game` hosted by `player` from `address`, with
    /// `generators` random-map scripts in the room's map list.
    pub fn open(
        player: &str,
        game: &str,
        address: Ipv4Addr,
        generators: u32,
    ) -> Result<WonLobby, String> {
        assert!(!player.is_empty(), "a host's name");
        assert!(!game.is_empty(), "a game's name");
        WonLobby::open_on(player, game, (address, crate::Ports::ORIGINAL), generators)
    }

    /// [`WonLobby::open`] on `ports` (the original's, or a test's free ones).
    pub fn open_on(
        player: &str,
        game: &str,
        (address, ports): (Ipv4Addr, crate::Ports),
        generators: u32,
    ) -> Result<WonLobby, String> {
        let (listener, pings) = bind_lobby(ports.lobby)?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let lobby = Lobby {
            broadcast: bind_udp(ports.broadcast)?,
            pings,
            listener,
            connections: Vec::new(),
        };
        lobby.broadcast.set_nonblocking(true).map_err(|e| e.to_string())?;
        lobby.pings.set_nonblocking(true).map_err(|e| e.to_string())?;
        // The ports as bound: the ones asked for, or those the OS chose for a test's 0.
        let bound = |port: Result<SocketAddr, std::io::Error>| port.map(|a| a.port());
        let ports = crate::Ports {
            broadcast: bound(lobby.broadcast.local_addr()).map_err(|e| e.to_string())?,
            lobby: bound(lobby.pings.local_addr()).map_err(|e| e.to_string())?,
        };
        let (player, game) = (crate::wide(player), crate::wide(game));
        let host = LanHost::new(&player, &game, address.octets(), generators);
        let alive_at = Instant::now() + ALIVE_PERIOD;
        let opened = WonLobby {
            lobby,
            host,
            direct: false,
            address: address.octets(),
            alive_at,
            chat: Vec::new(),
            ports,
            seated: Vec::new(),
            refused: false,
            networks: Vec::new(),
            unheard_since: Some(Instant::now()),
        };
        assert!(opened.lobby.connections.is_empty(), "nobody yet");
        assert!(!opened.host.started(), "not started");
        Ok(opened)
    }

    /// The ports the lobby listens on: those it was opened on, or the OS's choice for
    /// [`crate::Ports::ANY`].
    pub fn ports(&self) -> crate::Ports {
        assert!(self.ports.broadcast != 0, "bound");
        assert!(self.ports.lobby != 0, "bound");
        self.ports
    }

    /// One look at the sockets: "still here" every 15 s, broadcasts and pings answered, new
    /// connections accepted, every whole frame handed to the host, and a client silent too
    /// long closed. The notices, in order.
    pub fn poll(&mut self, say: &mut dyn FnMut(&str)) -> Result<Vec<Notice>, String> {
        if !self.direct && Instant::now() >= self.alive_at {
            self.alive_at += ALIVE_PERIOD;
            let alive = original::announcement(self.ports.lobby);
            let telling = (&alive[..], self.ports.broadcast);
            let sent = crate::networks::broadcast(&self.lobby.broadcast, telling, &self.networks);
            self.refused = crate::refused(&sent);
        }
        let hosted = (&self.host, self.ports.lobby, self.direct);
        let asked = answer_datagrams(&self.lobby, hosted, say);
        if accept(&mut self.lobby, say) || asked {
            self.unheard_since = None;
        }
        let now = seconds_now();
        let notices = read_connections(self, now, say)?;
        if let Some(connection) = self.host.silent(now) {
            say(&format!("connection {connection} silent over 300 s: closed"));
            self.close(connection, say);
        }
        assert!(self.lobby.connections.len() <= CONNECTIONS_MAX, "bounded");
        assert!(notices.len() <= 64 * CONNECTIONS_MAX, "a bounded read");
        Ok(notices)
    }

    /// How long the lobby has been open with no question, ping or connection from anyone; none
    /// once one came. A firewall that keeps the others out looks like this, and so does a
    /// network nobody else is on yet.
    pub fn unheard(&self) -> Option<Duration> {
        let quiet = self.unheard_since.map(|since| since.elapsed());
        assert!(quiet.is_none() || self.seated.is_empty(), "whoever is seated was heard");
        assert!(self.host.room().host(), "the host's room");
        quiet
    }

    /// Runs one of the host's own controls with the lobby's connections as its outbox.
    pub fn control<R>(&mut self, f: impl FnOnce(&mut LanHost, &mut dyn Outbox) -> R) -> R {
        let result = f(&mut self.host, &mut self.lobby);
        // Whoever the control put out of the room (a seat closed under a person) goes.
        let host = &self.host;
        let gone = self.seated.iter().filter(|s| host.client(s.0).is_none()).map(|s| s.1);
        for connection in gone.collect::<Vec<u32>>() {
            self.close(connection, &mut |_| {});
        }
        assert!(self.lobby.connections.len() <= CONNECTIONS_MAX, "bounded");
        assert!(self.host.room().host(), "the host's room");
        result
    }

    /// The chat lines heard since the last call.
    pub fn take_chat(&mut self) -> Vec<crate::Line> {
        let taken = std::mem::take(&mut self.chat);
        assert!(self.chat.is_empty(), "taken");
        assert!(taken.len() <= CHAT_KEPT_MAX, "bounded");
        taken
    }

    /// The host removes client `id` (the user list's Kick): everyone is told of the kick,
    /// then its connection is closed, so it leaves the room and the lobby. Whether `id` was here.
    pub fn kick(&mut self, id: u16, say: &mut dyn FnMut(&str)) -> bool {
        assert!(id != 0 && id != 1, "ids start at 1 and the host is 1: it is not kicked");
        let Some(at) = self.seated.iter().position(|s| s.0 == id) else { return false };
        let (_, connection) = self.seated[at];
        if let Err(error) = self.host.kicked(id, &mut self.lobby) {
            say(&format!("the kick is not told: {error:?}"));
        }
        self.close(connection, say);
        assert!(self.seated.iter().all(|s| s.0 != id), "forgotten");
        assert!(self.host.client(id).is_none(), "gone from the room");
        true
    }

    /// The host dissolves the game: every joiner is told the game is closed (the staging
    /// message the joiner's room reads as `Notice::Closed`) and the connections close.
    pub fn dissolve(&mut self) {
        assert!(self.lobby.connections.len() <= CONNECTIONS_MAX, "bounded");
        assert!(self.host.room().host(), "only the host dissolves");
        let mut body = [0u8; 4];
        let mut frame = [0u8; 16];
        if let Ok(length) = original_won::encode_staging(&original_won::Staging::Closed, &mut body)
            && let Ok(whole) =
                original_won::encode(&Message::GameData(&body[..length as usize]), &mut frame)
        {
            for connection in 0..self.lobby.connections.len() {
                self.lobby.send(u32::try_from(connection).unwrap_or(0), &frame[..whole as usize]);
            }
        }
        for connection in &mut self.lobby.connections {
            if let Some((stream, _, _)) = connection.take() {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
        }
        self.seated.clear();
        assert!(self.lobby.connections.iter().all(Option::is_none), "everyone closed");
    }

    /// Closes `connection`: its client leaves the room and the lobby, and everyone is told.
    fn close(&mut self, connection: u32, say: &mut dyn FnMut(&str)) {
        let at = connection as usize;
        if at < self.lobby.connections.len() {
            self.lobby.connections[at] = None;
        }
        self.seated.retain(|s| s.1 != connection);
        if let Ok(Some(id)) = self.host.disconnect(connection, &mut self.lobby) {
            say(&format!("client {id} left"));
        }
        assert!(self.lobby.connections.get(at).is_none_or(Option::is_none), "closed");
        assert!(self.lobby.connections.len() <= CONNECTIONS_MAX, "bounded");
    }
}

/// Makes a ping of the Direct Connect page's one of a LAN game's, which the host's room
/// answers; whether it was one.
fn as_lan(query: &mut [u8]) -> bool {
    let Ok((_, game_type, _)) = original::read_ping(query) else { return false };
    if game_type != crate::DIRECT_GAME_TYPE {
        return false;
    }
    query[3] = original::LAN_GAME_TYPE;
    assert!(query.len() > 3, "a whole query");
    assert!(original::read_ping(query).is_ok_and(|q| q.1 == original::LAN_GAME_TYPE));
    true
}

/// Answers broadcasts asking who is hosting, and pings.
/// The lobby's TCP listener and its UDP ping socket, both on `port`. With 0 (a test's), the
/// OS chooses the port for one of them and the other takes the same number, tried again with
/// another if it cannot. The two take turns at choosing: Windows gives ports out in order and
/// can keep a hundred in a row from one protocol alone, which that protocol's own choice skips.
fn bind_lobby(port: u16) -> Result<(TcpListener, UdpSocket), String> {
    let any = Ipv4Addr::UNSPECIFIED;
    let tries = if port == 0 { 64 } else { 1 };
    let mut last = String::new();
    for again in 0..tries {
        if again % 2 == 1 {
            let pings = bind_udp(port)?;
            let chosen = pings.local_addr().map_err(|e| e.to_string())?.port();
            assert!(port == 0 && chosen != 0, "a test's, and a real one");
            match TcpListener::bind(SocketAddrV4::new(any, chosen)) {
                Ok(listener) => return Ok((listener, pings)),
                Err(error) => last = format!("TCP {chosen}: {error}"),
            }
            continue;
        }
        let listener = TcpListener::bind(SocketAddrV4::new(any, port))
            .map_err(|e| format!("TCP {port}: {e}"))?;
        let chosen = listener.local_addr().map_err(|e| e.to_string())?.port();
        assert!(port == 0 || chosen == port, "the port asked for");
        match bind_udp(chosen) {
            Ok(pings) => {
                assert_eq!(pings.local_addr().map(|a| a.port()).ok(), Some(chosen), "one port");
                return Ok((listener, pings));
            }
            Err(error) => last = error,
        }
    }
    assert!(!last.is_empty(), "every try failed with a reason");
    Err(last)
}

/// Whether anyone asked.
fn answer_datagrams(
    lobby: &Lobby,
    (host, port, direct): (&LanHost, u16, bool),
    say: &mut dyn FnMut(&str),
) -> bool {
    let mut asked = false;
    let mut buffer = [0u8; LOBBY_DATAGRAM_BYTES_MAX as usize];
    let mut reply = [0u8; LOBBY_DATAGRAM_BYTES_MAX as usize];
    for _ in 0..DATAGRAMS_PER_POLL {
        let Some((length, from)) = crate::next_datagram(&lobby.broadcast, &mut buffer) else {
            break;
        };
        if !direct && read_broadcast(&buffer[..length]) == Ok(Broadcast::Solicit) {
            asked = true;
            let game = host.game_broadcast(port);
            if let Ok(length) = write_broadcast(&game, &mut reply) {
                let _ = lobby.broadcast.send_to(&reply[..length as usize], from);
                say(&format!("{from} asked who is hosting; answered"));
            }
        }
    }
    for _ in 0..DATAGRAMS_PER_POLL {
        let Some((length, from)) = crate::next_datagram(&lobby.pings, &mut buffer) else { break };
        let query = &mut buffer[..length];
        if direct && !as_lan(query) {
            continue;
        }
        if let Some(length) = host.ping_reply(query, &mut reply) {
            asked = true;
            let _ = lobby.pings.send_to(&reply[..length as usize], from);
            say(&format!("{from} pinged; answered"));
        }
    }
    assert!(buffer.len() == reply.len(), "one size");
    assert!(lobby.connections.len() <= CONNECTIONS_MAX, "bounded");
    asked
}

/// Takes one waiting connection. Whether someone connected, kept or not.
fn accept(lobby: &mut Lobby, say: &mut dyn FnMut(&str)) -> bool {
    assert!(lobby.connections.len() <= CONNECTIONS_MAX, "bounded before");
    let Ok((stream, from)) = lobby.listener.accept() else { return false };
    let SocketAddr::V4(from) = from else { return true };
    let free = lobby.connections.iter().position(Option::is_none);
    if free.is_none() && lobby.connections.len() >= CONNECTIONS_MAX {
        return true;
    }
    if stream.set_nonblocking(true).is_err() {
        return true;
    }
    let _ = stream.set_nodelay(true);
    let entry = Some((stream, from.ip().octets(), Vec::new()));
    match free {
        Some(at) => lobby.connections[at] = entry,
        None => lobby.connections.push(entry),
    }
    say(&format!("{from} connected to the lobby"));
    assert!(lobby.connections.len() <= CONNECTIONS_MAX, "bounded");
    true
}

/// Reads one connection's bytes into its whole frames; whether it closed or broke.
fn read_frames(connection: &mut Connection) -> (Vec<(u8, Vec<u8>)>, bool) {
    let (stream, _, pending) = connection;
    let mut chunk = [0u8; 2048];
    let mut closed = match stream.read(&mut chunk) {
        Ok(0) => true,
        Ok(length) => {
            pending.extend_from_slice(&chunk[..length]);
            false
        }
        Err(e) => e.kind() != ErrorKind::WouldBlock,
    };
    let mut frames: Vec<(u8, Vec<u8>)> = Vec::new();
    for _ in 0..FRAMES_PER_READ {
        match next_frame(pending) {
            Ok(Some(frame)) => {
                frames.push((frame.kind, frame.body.to_vec()));
                let used = frame.length as usize;
                pending.drain(..used);
            }
            Ok(None) => break,
            Err(_) => {
                closed = true;
                break;
            }
        }
    }
    assert!(frames.len() <= FRAMES_PER_READ as usize, "bounded");
    assert!(pending.len() < 1 << 20, "frames are taken as they complete");
    (frames, closed)
}

/// Reads every connection's bytes and hands its whole frames to the host, stamping each
/// frame's client at `now`.
fn read_connections(
    lobby: &mut WonLobby,
    now: u32,
    say: &mut dyn FnMut(&str),
) -> Result<Vec<Notice>, String> {
    let mut notices = Vec::new();
    for at in 0..lobby.lobby.connections.len() {
        let Some(connection) = lobby.lobby.connections[at].as_mut() else { continue };
        let peer = connection.1;
        let (frames, mut broken) = read_frames(connection);
        let number = u32::try_from(at).expect("bounded");
        for (kind, body) in frames {
            say_frame(kind, &body, peer, say);
            // Only a LAN game refuses a joiner of another network (007cb8e0 compares the
            // first two octets when the game's type is 1): a direct one is told its own.
            let seen = if lobby.direct { lobby.address } else { peer };
            let received = lobby.host.receive(number, kind, &body, seen, &mut lobby.lobby);
            lobby.host.stamp(number, now);
            match received {
                Ok(Notice::Refused { status }) => {
                    say(&format!("refused join, status {status}"));
                    broken = true;
                }
                Ok(Notice::None) => {}
                Ok(notice) => {
                    if let Notice::Seated { id, .. } = notice {
                        lobby.seated.push((id, number));
                    }
                    if let (Notice::Chat { id }, Ok(Message::Chat { flags, text, target })) =
                        (notice, original_won::decode(kind, &body))
                        && lobby.chat.len() < CHAT_KEPT_MAX
                    {
                        let text = narrow(text);
                        lobby.chat.push(crate::Line { sender: id, flags, target, text });
                    }
                    say(&format!("{notice:?}"));
                    notices.push(notice);
                }
                Err(e) => say(&format!("dropped a frame of type {kind}: {e:?}")),
            }
        }
        if broken {
            lobby.close(number, say);
        }
    }
    assert!(lobby.lobby.connections.len() <= CONNECTIONS_MAX, "bounded");
    assert!(notices.len() <= 64 * CONNECTIONS_MAX, "bounded");
    Ok(notices)
}

/// Prints a received frame: its bytes, and a join's name or a chat's text.
fn say_frame(kind: u8, body: &[u8], peer: [u8; 4], say: &mut dyn FnMut(&str)) {
    let text = match original_won::decode(kind, body) {
        Ok(Message::JoinRequest { name, .. }) => format!("join request from {:?}", narrow(name)),
        Ok(Message::Chat { text, .. }) => format!("chat {:?}", narrow(text)),
        Ok(Message::GameData(data)) => {
            format!("game data {:?}", original_won::decode_staging(data))
        }
        other => format!("{other:?}"),
    };
    let from = Ipv4Addr::from(peer);
    say(&format!("{from}: type {kind} [{}] {text}", hex_bytes(body)));
    assert!(body.len() < FRAME_BYTES_MAX as usize, "a frame's body");
    assert!(!from.is_unspecified() || peer == [0; 4], "the peer as given");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::join;
    use lockstep::original_room as room;
    use lockstep::original_won_join::{Claim, LanGuest, Notice as Heard, Phase, UNPINGED};

    type Done<'d> = dyn Fn(&WonLobby, &LanGuest<'_>, &[crate::Line]) -> bool + 'd;

    /// Over loopback on free ports: a joiner connects, is seated, and the two chat (the
    /// joiner's own line comes back to it in the host's relay, as to everyone); the
    /// host's screen changes the map size through `with_room` and the joiner's room follows,
    /// and the joiner's own colour request comes back granted.
    #[test]
    fn a_joiner_is_seated_chats_and_follows_the_room() {
        let at = (Ipv4Addr::LOCALHOST, crate::Ports::ANY);
        let mut host = WonLobby::open_on("Host", "Loop", at, 4).unwrap();
        let ports = host.ports();
        let mut quiet = |_: &str| {};
        host.poll(&mut quiet).unwrap();
        assert!(host.unheard().is_some(), "nobody has come yet");
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, ports.lobby));
        let mut lobby = join::Lobby::connect(address).unwrap();
        let name = crate::wide("Al");
        let claim = Claim {
            name: &name,
            password: &[],
            version: &[],
            number: 0,
            ping: UNPINGED,
            hello: None,
        };
        let mut guest = LanGuest::new(claim, 4);
        guest.connect(&mut lobby).unwrap();
        let mut chat = Vec::new();
        let mut heard_by_host = Vec::new();
        // Polls both until `done` holds, for five seconds at most.
        let mut step = |host: &mut WonLobby,
                        lobby: &mut join::Lobby,
                        guest: &mut LanGuest<'_>,
                        done: &Done<'_>| {
            for _ in 0..2500 {
                host.poll(&mut quiet).unwrap();
                heard_by_host.extend(host.take_chat());
                for heard in lobby.pump(guest).unwrap() {
                    chat.extend(heard.chat);
                    assert!(heard.notice != Heard::Closed, "open");
                }
                if done(host, guest, &chat) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        step(&mut host, &mut lobby, &mut guest, &|_, g, _| g.phase() == Phase::Seated);
        assert_eq!(guest.phase(), Phase::Seated);
        assert_eq!(lobby.names.values().cloned().collect::<Vec<_>>(), ["Host", "Al"]);
        guest.chat(0, &crate::wide("yo"), 0, &mut lobby).unwrap();
        host.control(|h, out| h.say(0, &crate::wide("hi"), 0, out)).unwrap();
        host.control(|h, out| {
            h.with_room(|r, sink| r.set_option(room::MAP_SIZE, 4, true, sink), out)
        })
        .unwrap();
        guest
            .with_room(|r, sink| r.change_player_option(1, room::COLOUR, 5, sink), &mut lobby)
            .unwrap();
        let colour = |r: &room::Room| r.slot(1).map(|s| s.options[2]);
        step(&mut host, &mut lobby, &mut guest, &|h, g, c| {
            c.len() >= 2 && colour(g.room()) == Some(5) && colour(h.host.room()) == Some(5)
        });
        let line =
            |sender, text: &str| crate::Line { sender, flags: 0, target: 0, text: text.into() };
        assert_eq!(heard_by_host, [line(2, "yo")]);
        chat.sort_by_key(|l| l.sender);
        assert_eq!(chat, [line(1, "hi"), line(2, "yo")]);
        assert_eq!(guest.room().option(room::MAP_SIZE), 4, "the joiner follows");
        assert_eq!(colour(host.host.room()), Some(5), "granted");
        assert_eq!(colour(guest.room()), Some(5), "and told");
    }
}
