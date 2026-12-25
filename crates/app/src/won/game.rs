//! From the LAN room's Start to the world being built (`notes/neoee_host.md` 2 and 3,
//! `notes/neoee_join.md` 3 and 6): the connecting phase over the original's game protocol,
//! with the lobby still served beside it, then the game the room agreed as the app builds it.
//!
//! The host (the room's Start, 007dac40) opens the game port (UDP 33334) with a
//! `lockstep::original_server::Server` made from its room, as `cargo lan won-serve` does: the
//! options from the room (0067d925), the sixteen blocks with each person's name, a seed from
//! the clock. When every person has joined it starts loading (0x5d). A joiner, at the host's
//! Start, sends its connection request to the host's game port from its lobby address
//! (`lockstep::original_guest::Guest`), says so over the lobby once admitted (0x68, the
//! connecting dialog's row), and waits for the 0x5d's seed, as `cargo lan won-join` does.
//!
//! Either side then has a [`Started`]: the game to build (a random map as the app's setup
//! settings, or a scenario's file), the person's world player, and the connection, which
//! `won::playing` plays once the world is built.

use super::progress::Progress;
use crate::lan_saves::Table;
use crate::lobby_messages::{CHECK_COUNT, Check};
use crate::saved_players::Sitting;
use crate::setup::{self, Kind, Settings, Slot};
use game::agreed::Agreed;
use game::create_game::{BLOCKS, Block};
use lan::game::{Hosted, Joined};
use lan::host::WonLobby;
use lan::join;
use lockstep::original_guest::{self, Guest, Outbox as Datagrams};
use lockstep::original_guest_map as guest_map;
use lockstep::original_lobby::{self as lobby, GameOptions, PlayerInformation};
use lockstep::original_room::{self as room, Connection};
use lockstep::original_server::{self as server, Config, Phase, Server};
use lockstep::original_won::LanHost;
use lockstep::original_won_join::{self as won_join, LanGuest, Notice};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use world_builder::scenario_game::{free_blocks, physics_start, ticks_run_of};

/// The original's game port.
pub const GAME_PORT: u16 = lockstep::original::GAME_PORT;
/// Connection requests before giving up: the first, after 10 s, then every 5 s for a minute
/// (as `cargo lan won-join`).
const ATTEMPTS: u32 = 12;
/// Where a scenario the host names is looked for, in order.
pub(super) const SCENARIO_FOLDERS: [&str; 2] =
    ["game/installed/Empire Earth/Data/Scenarios", "game"];
/// Where a room's game file is downloaded, and so looked for first: the install's saved
/// games, whatever the file's kind (`EELobbyFn2988E9` 0067f1e5).
pub(super) const DOWNLOADS: &str = "game/installed/Empire Earth/Data/Saved Games";

/// The options the room does not set, as a fresh game holds them (`cargo lan won-serve`'s).
const BASE_OPTIONS: GameOptions<'static> = GameOptions {
    custom_civilizations: 0,
    unapplied: 0,
    cheats: 0,
    difficulty: 1,
    ending_epoch: 13,
    speed: 0,
    game_type: lobby::GAME_RANDOM_MAP,
    variant: 1,
    lock_speed: 0,
    lock_teams: 0,
    map_size: 1,
    record: 0,
    resources: 0,
    reveal: 0,
    starting_epoch: 1,
    unit_limit: 200,
    victory: 1,
    wonders: 0,
    map: b"",
};

/// The connection after Start: the host's game socket with its lobby, or a joiner's with its
/// lobby connection (closed lobbies are dropped: the game goes on without them).
#[derive(Debug)]
pub enum Link {
    Host { hosted: Box<Hosted>, lobby: Option<Box<WonLobby>> },
    Guest { joined: Box<Joined>, lobby: Option<(Box<join::Lobby>, Box<LanGuest<'static>>)> },
}

impl Link {
    /// Serves the lobby beside the game: a host's relays each joiner's connecting row (0x68
    /// to 0x69), a joiner's keeps its connection alive. A lobby that closed is dropped.
    /// Whether a joiner's host cancelled its connecting dialog (0x6a, 00679d26).
    pub fn pump_lobby(&mut self) -> bool {
        let mut cancelled = false;
        let closed = match self {
            Link::Host { lobby: Some(lobby), .. } => lobby.poll(&mut |_| {}).is_err(),
            Link::Guest { lobby: Some((connection, guest)), .. } => match connection.pump(guest) {
                Ok(heard) => {
                    cancelled = heard.iter().any(|h| h.notice == Notice::ConnectCancelled);
                    false
                }
                Err(_) => true,
            },
            Link::Host { lobby: None, .. } | Link::Guest { lobby: None, .. } => false,
        };
        if closed {
            match self {
                Link::Host { lobby, .. } => *lobby = None,
                Link::Guest { lobby, .. } => *lobby = None,
            }
        }
        let open = match self {
            Link::Host { lobby, .. } => lobby.is_some(),
            Link::Guest { lobby, .. } => lobby.is_some(),
        };
        assert!(!closed || !open, "a closed lobby dropped");
        assert!(!cancelled || open, "the host that cancelled is there");
        cancelled
    }

    /// The connecting dialog's rows: each person's name in seat order and how far it is.
    fn rows(&self) -> Vec<(String, Connection)> {
        let (names, phase) = match self {
            Link::Host { lobby: Some(lobby), .. } => {
                let name_of =
                    |id: u16| lobby.host.client(id).map(|c| lan::narrow(c.0)).unwrap_or_default();
                (super::lan::slot_names(lobby.host.room(), &name_of), lobby.host.connecting())
            }
            Link::Guest { lobby: Some((connection, guest)), .. } => {
                let name_of = |id: u16| connection.names.get(&id).cloned().unwrap_or_default();
                (super::lan::slot_names(guest.room(), &name_of), guest.connecting())
            }
            Link::Host { lobby: None, .. } | Link::Guest { lobby: None, .. } => return Vec::new(),
        };
        let Some(phase) = phase else { return Vec::new() };
        let rows: Vec<(String, Connection)> = (0..room::ROWS)
            .zip(names)
            .filter_map(|(slot, name)| phase.row(slot).map(|state| (name, state)))
            .collect();
        assert!(rows.len() <= usize::from(room::ROWS), "a row a seat");
        assert!(phase.row(0).is_none() || !rows.is_empty(), "the host's row");
        rows
    }
}

/// The game the room started, as the app builds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Build {
    /// A random map from these setup settings (`crate::skirmish`).
    Random(Settings),
    /// A scenario's file.
    Scenario(PathBuf),
    /// A saved game's file, resumed where it was saved (`notes/neoee_host.md` 13).
    SavedGame(PathBuf),
    /// A game on a random map saved by the port (`crate::lan_saves`): its settings, by this
    /// machine's number for the map's script, and the file with its state.
    Resumed(Settings, PathBuf),
}

impl Build {
    /// The file a scenario or saved game is built from.
    pub fn file(&self) -> Option<&Path> {
        let file = match self {
            Build::Random(_) | Build::Resumed(..) => None,
            Build::Scenario(path) | Build::SavedGame(path) => Some(path.as_path()),
        };
        let drawn = matches!(self, Build::Random(_) | Build::Resumed(..));
        assert_eq!(file.is_none(), drawn, "files for file games");
        assert!(file.is_none_or(|f| f.file_name().is_some()), "a file by name");
        file
    }
}

/// A game started: what to build, the person's world player, the world players the people
/// play (a bit each), and the connection.
#[derive(Debug)]
pub struct Started {
    pub build: Build,
    pub own: u8,
    pub people: u32,
    /// A random map's game as its saves describe it; none for a file's.
    pub table: Option<Table>,
    /// A file's game's people as the lobby's blocks seat them; none for a random map's, whose
    /// `table` holds them.
    pub sitting: Vec<Sitting>,
    /// The 0x5d's seed: the random map's and the synchronized generator's.
    pub seed: u32,
    pub link: Link,
    /// Network slots and the world players they play, heard while connecting (0x6a).
    pub seats: Vec<(u8, u8)>,
    /// The room's option boxes (options 12 to 16, the 0xa9's bytes): the reveal, the custom
    /// civilizations, the locks and the cheat codes, which a WON room turns off.
    pub checks: [bool; CHECK_COUNT],
    /// The loading screen's rows, and what arrived while the game was built.
    pub progress: Progress,
    /// What the lobby says when the host is lost while the game loads (its `GameDissolvedDetails`);
    /// none for a game joined by its address alone.
    pub dissolved: Option<String>,
}

impl Started {
    /// A scenario's synchronized generator seed: its multiplayer chunk's state, which wins
    /// over the 0x5d's seed, else that seed ([`physics_start`]); and the physics tick it
    /// counts on from, the checksum's term. A random map's: the seed, and none.
    pub fn scenario_start(&self) -> Result<(u32, u32), String> {
        let Some(path) = self.build.file() else { return Ok((self.seed, 0)) };
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let start = physics_start(&bytes)?.unwrap_or((self.seed, 0));
        assert!(start.0 < 1 << 31, "a generator state");
        assert!(!bytes.is_empty(), "a file");
        Ok(start)
    }

    /// The ticks the file's game had run (`EEPhysics+0xb4`), which the original counts on from in
    /// its out-of-sync dump; 0 for a random map, or a file without the count.
    pub fn ticks_run(&self) -> Result<u32, String> {
        let Some(path) = self.build.file() else { return Ok(0) };
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let run = ticks_run_of(&bytes)?;
        assert!(!bytes.is_empty(), "a file");
        assert!(path.is_absolute() || path.exists(), "the file just read");
        Ok(run)
    }

    /// Each world player's custom chat recipients at the start, a bit each by player: a
    /// scenario's as its file holds them (`EEPlayer::Load` step 11), else every flag set
    /// (`EEPlayer::InitializeState` 00557182). A file that cannot be read keeps the defaults.
    pub fn chat_recipients(&self) -> [u32; lockstep::original_chat::PLAYERS] {
        let mut recipients =
            [lockstep::original_chat::CUSTOM_ALL; lockstep::original_chat::PLAYERS];
        if let Some(path) = self.build.file()
            && let Ok(bytes) = std::fs::read(path)
            && let Err(error) = scenario_recipients(&bytes, &mut recipients)
        {
            eprintln!("{}: the chat recipients: {error}", path.display());
        }
        assert!(recipients.iter().all(|r| *r <= lockstep::original_chat::CUSTOM_ALL), "17 bits");
        assert_eq!(recipients.len(), 17, "a slot each");
        recipients
    }

    /// The command line the game runs with: the game to build, the person's slot and the
    /// room's option boxes.
    pub fn arguments(&self) -> Vec<String> {
        let game = match &self.build {
            Build::Random(settings) | Build::Resumed(settings, _) => {
                vec!["--random-map".to_owned(), settings.encode()]
            }
            Build::Scenario(path) => vec!["--scenario".to_owned(), path.display().to_string()],
            Build::SavedGame(path) => {
                vec!["--saved-game".to_owned(), path.display().to_string()]
            }
        };
        let checks = vec!["--lobby-checks".to_owned(), setup::checks_text(self.checks)];
        let slot = vec!["--player".to_owned(), self.own.to_string()];
        let resumed = match &self.build {
            Build::Resumed(_, path) => vec!["--resume".to_owned(), path.display().to_string()],
            _ => Vec::new(),
        };
        let arguments = [game, slot, checks, resumed].concat();
        assert!(arguments.len() == 6 || arguments.len() == 8, "game, slot, boxes and a save");
        assert!(self.own >= 1, "the person plays a world player");
        arguments
    }
}

/// The connecting phase: the link, what the screen is told, and the app's map types.
#[derive(Debug)]
pub struct Connecting {
    link: Option<Link>,
    pub notes: Vec<String>,
    map_types: Vec<String>,
    seats: Vec<(u8, u8)>,
    here: PathBuf,
    /// Where the room's game file is looked for first: the downloads (by default the
    /// install's saved games, [`DOWNLOADS`]).
    pub downloads: PathBuf,
    /// The very file the host chose: another of its name in a folder looked in first (an older
    /// download, say) would be a different game from the one its joiners fetched.
    pub chosen: Option<PathBuf>,
    /// The host's trial of its random map, until it is known to come out.
    trial: Option<Trial>,
    /// When the host started loading.
    loading: Option<std::time::Instant>,
    /// The host cancelled its connecting dialog.
    cancelled: bool,
    /// What a joiner waits on once it is in the game.
    waiting: Waiting,
    /// The string of a 0x23 that ended this joiner's stay before anything loaded, 0 for the
    /// silent one (`super::playing::dismissal`).
    pub dismissed: Option<u32>,
    /// For [`Started::dissolved`].
    pub dissolved: Option<String>,
}

/// How long a joiner goes on once nothing can come of it any more ([`Waiting::over`]). A NeoEE
/// host writes three times a second all through its loading, however slow it is.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(10);

/// What a joiner knows of a start that stays out.
#[derive(Clone, Copy, Debug, Default)]
struct Waiting {
    /// The lobby's connection closed.
    closed: bool,
    /// When the others were first heard loading, this joiner not told to.
    left_behind: Option<std::time::Instant>,
}

impl Waiting {
    /// Why this joiner need not wait any longer, if so: the lobby closed and the host has been
    /// `quiet` on the game's port for `patience`, or the others have been loading that long
    /// without it. A host that is only slow does neither **[port: the original waits until the
    /// person leaves the dialog, which closes once everyone is connected]**.
    fn over(
        &self,
        quiet: std::time::Duration,
        patience: std::time::Duration,
    ) -> Option<&'static str> {
        assert!(!patience.is_zero(), "some patience");
        if self.closed && quiet >= patience {
            return Some(HOST_GONE);
        }
        let behind = self.left_behind.is_some_and(|since| since.elapsed() >= patience);
        assert!(!behind || self.left_behind.is_some(), "left behind");
        behind.then_some(START_MISSED)
    }
}

/// What is left of the lobby when the connecting phase ends without a game.
#[derive(Debug)]
pub enum Back {
    /// The host's room, open again.
    Host(Box<WonLobby>),
    /// The room of the host that cancelled.
    Guest(Box<join::Lobby>, Box<LanGuest<'static>>),
    /// Nothing: the list.
    List,
}

/// Bytes kept for the rest of the process: the game's configuration borrows its names and
/// strings for as long as the game runs, and a process plays its games one after another.
fn kept(bytes: Vec<u8>) -> &'static [u8] {
    let kept: &'static [u8] = Box::leak(bytes.into_boxed_slice());
    assert!(kept.len() < 1 << 16, "a name or an address");
    kept
}

impl Connecting {
    /// The host's game, from its room after Start: the game port opened on `port` for a
    /// server made as `cargo lan won-serve` makes it, the lobby kept beside it.
    pub fn host(
        here: &Path,
        lobby: Box<WonLobby>,
        (address, port): (std::net::Ipv4Addr, u16),
    ) -> Result<Connecting, String> {
        let room = lobby.host.room().clone();
        assert!(room.host(), "the host's room");
        let map_types = crate::skirmish::map_types(here);
        // A file game's options name the file (0067d925 hands the room's file name over).
        let map = if let Some(file) = room.file().filter(|_| room.plays_file()) {
            kept(lan::narrow(file.name()).into_bytes())
        } else {
            let index = usize::try_from(room.option(room::MAP_TYPE)).unwrap_or(usize::MAX);
            // By the room's order, which is NeoEE's.
            let listed = super::room::map_types(here);
            let script = listed.get(index).ok_or("the room's map type is not a script")?;
            // The generator's name, which is the script's without `.rmv` (0066d6ac): an original
            // that finds no generator of exactly this name plays its first one (00524b8f).
            kept(script.clone().into_bytes())
        };
        let names: Vec<&'static [u8]> = (0..room::ROWS)
            .map(|index| {
                let client = room.slot(index).map_or(0, |s| s.client);
                let name = lobby.host.client(client).map(|(name, _)| lan::narrow(name));
                kept(name.unwrap_or_default().into_bytes())
            })
            .collect();
        let blocks: [PlayerInformation<'static>; 16] = core::array::from_fn(|index| {
            let index = u8::try_from(index).expect("sixteen blocks");
            let name = names.get(usize::from(index)).copied().unwrap_or(b"");
            let mut block = room.player_block(index, name);
            block.ready = u8::from(block.kind == lobby::BLOCK_HUMAN);
            block
        });
        let config = Config {
            options: room.game_options(BASE_OPTIONS, map),
            blocks,
            seed: seed_from_clock(),
            host_address: kept(address.to_string().into_bytes()),
            version: won_join::NEOEE_VERSION,
            content: won_join::NEOEE_CONTENT,
            rate: 20,
            grant: 7,
            interval_ms: server::SEND_INTERVAL_MS,
            first_number: 1,
        };
        let trial = try_map(here, &config)?;
        let hosted = Hosted::open(Box::new(Server::new(config)), port)?;
        let notes = vec![format!("waiting for everyone to join the game on UDP {}", hosted.port())];
        let link = Link::Host { hosted: Box::new(hosted), lobby: Some(lobby) };
        let mut connecting = Connecting::with(here, link, notes, map_types);
        connecting.trial = trial;
        assert!(!names[0].is_empty(), "the host is seated");
        Ok(connecting)
    }

    /// A joiner's game after the host's Start: the connection request to `host`'s game port
    /// `port`, as `name`, claiming NeoEE's version, the lobby kept beside it; none when the
    /// game is joined by its address alone (`-joinbyip`, `CommandLineJoinByIp_0052290d`).
    pub fn guest(
        here: &Path,
        lobby: Option<(Box<join::Lobby>, Box<LanGuest<'static>>)>,
        (host, port): (IpAddr, u16),
        name: &str,
    ) -> Result<Connecting, String> {
        let config = original_guest::Config {
            name: kept(name.as_bytes().to_vec()),
            version: won_join::NEOEE_VERSION,
            content: won_join::NEOEE_CONTENT,
            behind_firewall: false,
            attempts: ATTEMPTS,
            neoee: true,
        };
        let joined = Joined::open(Box::new(Guest::new(config)), host, port)?;
        let link = Link::Guest { joined: Box::new(joined), lobby };
        let notes = vec![format!("joining the game at {host}:{port}")];
        let connecting = Connecting::with(here, link, notes, crate::skirmish::map_types(here));
        assert!(!name.is_empty(), "a name to join by");
        Ok(connecting)
    }

    fn with(here: &Path, link: Link, notes: Vec<String>, map_types: Vec<String>) -> Connecting {
        let seats = Vec::new();
        let (link, loading, downloads) = (Some(link), None, here.join(DOWNLOADS));
        let here = here.into();
        let (cancelled, waiting) = (false, Waiting::default());
        let connecting = Connecting {
            link,
            notes,
            map_types,
            seats,
            here,
            downloads,
            chosen: None,
            trial: None,
            loading,
            cancelled,
            waiting,
            dismissed: None,
            dissolved: None,
        };
        assert!(connecting.link.is_some(), "connected");
        assert!(connecting.seats.is_empty(), "nobody seated yet");
        connecting
    }

    /// The connecting dialog's rows ([`Link::rows`]), none once the game is handed on.
    pub fn rows(&self) -> Vec<(String, Connection)> {
        let rows = self.link.as_ref().map(Link::rows).unwrap_or_default();
        assert!(rows.len() <= usize::from(room::ROWS), "a row a seat");
        assert!(self.link.is_some() || rows.is_empty(), "handed on");
        rows
    }

    /// The host's game port as bound (the OS's choice when asked for 0), while connecting.
    #[cfg(test)]
    pub fn game_port(&self) -> Option<u16> {
        let Some(Link::Host { hosted, .. }) = &self.link else { return None };
        let port = hosted.port();
        assert!(port != 0, "bound");
        Some(port)
    }

    /// This joiner writes from any port, as NeoEE does, so the host marks it as one that
    /// cannot host (`lan::guest_port`).
    #[cfg(test)]
    pub fn write_from_any_port(&mut self) {
        if let Some(Link::Guest { joined, .. }) = &mut self.link {
            joined.write_from_any_port().expect("a port");
            assert!(!lan::guest_port::OWN_PORTS.contains(&joined.port()), "not the port's");
        }
    }

    /// This joiner is numbered as an original host would number it (`lan::numbering`), from its
    /// request on.
    #[cfg(test)]
    pub fn count_from_zero(&mut self) {
        if let Some(Link::Guest { joined, .. }) = &mut self.link {
            assert!(joined.from_zero || joined.guest.seat().is_none(), "before it is admitted");
            joined.from_zero = true;
            assert!(joined.from_zero, "set");
        }
    }

    /// The host's side of the game, while connecting.
    #[cfg(test)]
    pub fn hosted(&mut self) -> Option<&mut Hosted> {
        let Some(Link::Host { hosted, .. }) = &mut self.link else { return None };
        assert!(hosted.port() != 0, "bound");
        Some(hosted)
    }

    /// Makes the host's trial of its map end as one whose lists fill up.
    #[cfg(test)]
    pub fn refuse_map(&mut self) {
        assert!(self.trial.is_some(), "a host's random map is tried");
        self.trial = Some(std::thread::spawn(|| Err("random map: TooLarge".to_owned())));
        assert!(self.loading.is_none(), "nobody loads yet");
    }

    /// Whether this is the host's dialog.
    pub fn hosts(&self) -> bool {
        matches!(self.link, Some(Link::Host { .. }))
    }

    /// Whether the host cancelled its dialog, which puts a joiner back in the room.
    pub fn cancelled(&self) -> bool {
        self.cancelled
    }

    /// The dialog ends without a game (`EELobbyRunConnectDialog` 0067c5d4): a host opens its
    /// game again and tells everyone, staying in the room; a joiner whose host cancelled is in
    /// the room too; one that cancels itself says so (0x68 with 0) and leaves.
    pub fn give_up(mut self) -> Back {
        let back = match self.link.take() {
            Some(Link::Host { lobby: Some(mut lobby), .. }) => {
                match lobby.control(LanHost::cancel_start) {
                    Ok(()) => Back::Host(lobby),
                    Err(_) => Back::List,
                }
            }
            Some(Link::Guest { lobby: Some((mut connection, guest)), .. }) => {
                if self.cancelled {
                    Back::Guest(connection, guest)
                } else {
                    // A host gone already needs no telling.
                    let _ = guest.connected(false, connection.as_mut());
                    Back::List
                }
            }
            _ => Back::List,
        };
        assert!(self.link.is_none(), "the game's socket closed");
        assert!(!matches!(back, Back::Guest(..)) || self.cancelled, "only a cancelled joiner");
        back
    }

    /// One look at the network: the lobby, then the game. The game to build once the host
    /// starts loading; an error when the join failed.
    pub fn poll(&mut self) -> Result<Option<Started>, String> {
        let Some(link) = self.link.as_mut() else { return Err("already started".to_owned()) };
        let lobby_open = |link: &Link| matches!(link, Link::Guest { lobby: Some(_), .. });
        let open = lobby_open(link);
        self.cancelled |= link.pump_lobby();
        if open && !lobby_open(link) {
            self.waiting.closed = true;
            self.notes.push("the lobby closed".to_owned());
        }
        if self.cancelled {
            return Ok(None);
        }
        let loaded = match link {
            Link::Host { hosted, .. } => {
                let ready = map_comes_out(&mut self.trial)?;
                host_poll((hosted, ready), &mut self.loading, &mut self.notes)
            }
            Link::Guest { joined, lobby } => {
                let maps = &self.map_types;
                let told = (&mut self.notes, &mut self.seats, &mut self.dismissed);
                let loaded = guest_poll((joined, maps), lobby, told)?;
                let percents = joined.guest.percents();
                let others_load = (0..16).any(|row| percents.row(row) > 0);
                if others_load && self.waiting.left_behind.is_none() {
                    self.waiting.left_behind = Some(std::time::Instant::now());
                }
                if loaded.is_none()
                    && let Some(why) = self.waiting.over(joined.quiet(), PATIENCE)
                {
                    return Err(why.to_owned());
                }
                loaded
            }
        };
        let Some((options, (kinds, names), seed, own_block)) = loaded else { return Ok(None) };
        let (build, own, people, table, sitting) = build_of(
            (&self.here, &self.downloads, self.chosen.as_deref()),
            (&options, (&kinds, &names), seed),
            own_block,
            &self.map_types,
        )?;
        let link = self.link.take().expect("the link");
        let seats = core::mem::take(&mut self.seats);
        let progress = Progress::of(&link, (own_block, people), &self.here);
        let checks = checks_of(&options);
        let dissolved = self.dissolved.take();
        let started = Started {
            build,
            own,
            people,
            table,
            sitting,
            seed,
            link,
            seats,
            checks,
            progress,
            dissolved,
        };
        assert!(started.own >= 1, "the person plays");
        assert!(started.people & (1 << started.own) != 0, "the person among the people");
        Ok(Some(started))
    }
}

/// The option boxes of the options a game starts with (0xa9), by [`Check`]'s index.
fn checks_of(options: &GameOptions) -> [bool; CHECK_COUNT] {
    let checks = Check::ALL.map(|check| {
        let value = match check {
            Check::RevealMap => options.reveal,
            Check::TeamIslands => options.custom_civilizations,
            Check::LockTeams => options.lock_teams,
            Check::LockSpeed => options.lock_speed,
            Check::CheatCodes => options.cheats,
        };
        value != 0
    });
    assert_eq!(checks[Check::CheatCodes.index()], options.cheats != 0, "each its byte");
    assert_eq!(checks[Check::RevealMap.index()], options.reveal != 0, "in the index's order");
    checks
}

/// What the host's start of loading says to build: the options, each block, the seed and the
/// person's block.
type Loading = (GameOptions<'static>, (Blocks, Names), u32, u8);
/// The sixteen blocks, and their people's names. A NeoEE host's start seats rows past the room's
/// eight slots too.
type Blocks = [Block; BLOCKS];
type Names = [String; BLOCKS];

/// A map generated on the side, only to learn whether it comes out.
type Trial = std::thread::JoinHandle<Result<(), String>>;
/// The trial's stack: the generator keeps its lists on it.
const TRIAL_STACK_BYTES: usize = 64 << 20;

/// Starts generating the random map of the game in `config`, before anybody is told to load: a
/// script may ask for more than the generator's lists hold (`random_map::script::Error`), and a
/// game must not start for some and fail for the rest. None for a scenario or a saved game.
fn try_map(here: &Path, config: &Config<'static>) -> Result<Option<Trial>, String> {
    if config.options.game_type != lobby::GAME_RANDOM_MAP {
        return Ok(None);
    }
    let (here, options, seed) = (here.to_owned(), config.options, config.seed);
    let kinds = config.blocks.map(|sent| guest_map::block(&sent));
    let generate = move || {
        let game = guest_map::agreed(&options, &kinds, seed).ok_or("not a random map")?;
        let terms = world_builder::agreed_game::terms(&here, &game)?;
        let wanted = world_builder::agreed_game::wanted(&game, &terms);
        world_builder::map::generate(&here, &wanted, &mut |_| Ok(())).map(|_| ())
    };
    assert!(seed < 1 << 31, "the seed everybody gets");
    let thread = std::thread::Builder::new().name("map trial".to_owned());
    let started = thread.stack_size(TRIAL_STACK_BYTES).spawn(generate);
    started.map(Some).map_err(|e| format!("the map could not be tried: {e}"))
}

/// Whether the host's map is known to come out: false while the trial still runs, an error for
/// the host to read when the map cannot be made. Nobody has been told to load by then.
fn map_comes_out(trial: &mut Option<Trial>) -> Result<bool, String> {
    if trial.as_ref().is_some_and(|t| !t.is_finished()) {
        return Ok(false);
    }
    let Some(done) = trial.take() else { return Ok(true) };
    let made = done.join().unwrap_or_else(|_| Err("the generator stopped".to_owned()));
    assert!(trial.is_none(), "tried once");
    made.map(|()| true)
        .map_err(|why| format!("This map cannot be made ({why}). Choose another map type or size."))
}

/// How long the host goes on sending after it starts loading, before it builds its own world:
/// the 0x5d goes out in the next communications tick, so the joiners load while it builds
/// **[port: the original's host loads in the background of its sending]**.
const HAND_OVER: std::time::Duration = std::time::Duration::from_millis(1500);

/// The host's look at the game's port; loading starts once everybody joined and the map is
/// known to come out (`ready`).
fn host_poll(
    (hosted, ready): (&mut Hosted, bool),
    loading: &mut Option<std::time::Instant>,
    notes: &mut Vec<String>,
) -> Option<Loading> {
    let (heard, dropped) = hosted.poll();
    for heard in &heard {
        if let Some((peer, slot, _)) = heard.joined {
            let from = hosted.address(peer).map_or_else(String::new, |a| a.to_string());
            notes.push(format!("{from} joined the game (network slot {slot})"));
        }
        if let Some(slot) = heard.passed_over {
            let marked = "is not the port's own: marked as unable to host";
            notes.push(format!("network slot {slot} {marked}"));
        }
        if let Some((peer, result)) = heard.refused {
            let from = hosted.address(peer).map_or_else(String::new, |a| a.to_string());
            notes.push(format!("{from} was refused (result {result:#x})"));
        }
    }
    notes.extend(dropped.into_iter().map(|d| format!("dropped a datagram from {d}")));
    if ready && hosted.server.phase() == Phase::Joining && hosted.server.everyone_joined() {
        hosted.server.start_loading();
        *loading = Some(std::time::Instant::now());
        notes.push(format!("everyone joined: loading with seed {}", hosted.server.config().seed));
    }
    if loading.is_none_or(|since| since.elapsed() < HAND_OVER) {
        return None;
    }
    let config = *hosted.server.config();
    let kinds = config.blocks.map(|sent| guest_map::block(&sent));
    let names = core::array::from_fn(|at| crate::lan_saves::name_of(config.blocks[at].name));
    assert_eq!(hosted.server.phase(), Phase::Loading, "loading");
    Some((config.options, (kinds, names), config.seed, 0))
}

fn guest_poll(
    (joined, map_types): (&mut Joined, &[String]),
    lobby: &mut Option<(Box<join::Lobby>, Box<LanGuest<'static>>)>,
    (notes, seats, dismissed): (&mut Vec<String>, &mut Vec<(u8, u8)>, &mut Option<u32>),
) -> Result<Option<Loading>, String> {
    let before = joined.guest.joining();
    let (_, step) = joined.elapse();
    if step == lockstep::original_join::Step::Send {
        notes.push(format!("connection request to {}", joined.peer));
    }
    if gave_up(before, joined.guest.joining()) {
        // No answer to the last request: the client reports 0 (`NESynchronousClient::Main`
        // lle:100526f0) and `EEClient::ShowConnectFailure` (004afee1) tells a game from the
        // lobby's host that this joiner failed (0067c6a0, 0x68 with 0), showing nothing, as a
        // refusal does. It would show 0x271c only with the network flag (`DAT_00918c24`) clear,
        // and every join sets it first (00402e2b), a join by address too: the box shown then is
        // the port's, since that person has no dialog to read **[port]**.
        let Some((connection, guest)) = lobby.as_mut() else { return Err(NO_ANSWER.to_owned()) };
        guest.connected(false, connection.as_mut()).map_err(|e| format!("{e:?}"))?;
        notes.push(NO_ANSWER.to_owned());
    }
    for _ in 0..64 {
        let Some((datagram, _)) = joined.receive() else { break };
        let mut out = Datagrams::default();
        // A datagram the client cannot read is dropped and the join goes on, as the original
        // client drops one its factory makes nothing of (`NESynchronousClient::Receive`
        // lle:10052d3f, `ConvertMemoryToMessage` 1004cfee), and as the port does once loading
        // and in play. Before, one such datagram from the host ended the join.
        let Ok(heard) = joined.guest.receive(&datagram, &mut out) else { continue };
        joined.send(&out);
        if let Some(result) = heard.refused {
            // The lobby is told (0067c6a0): everyone's row for this person says it failed, and
            // the dialog stays until someone cancels (0067c5d4).
            let refused = format!("the host refused: {}", original_guest::refusal(result));
            let Some((connection, guest)) = lobby.as_mut() else { return Err(refused) };
            guest.connected(false, connection.as_mut()).map_err(|e| format!("{e:?}"))?;
            notes.push(refused);
        }
        if let Some(string) = heard.dropped.and_then(super::playing::dismissal) {
            // The host ended its game or removed this joiner before anything loaded
            // (`EEABootClientFromCanceledGame::Execute` 00401743, in or out of a lobby).
            *dismissed = Some(string);
            return Err(HOST_ENDED.to_owned());
        }
        if let Some((slot, block)) = heard.joined {
            notes.push(format!("admitted: network slot {slot}, lobby block {block}"));
            if let Some((connection, guest)) = lobby.as_mut() {
                guest.connected(true, connection.as_mut()).map_err(|e| format!("{e:?}"))?;
            }
        }
        // The host's map by name, before it says to load: a computer without it goes no further,
        // and the lobby hears that this joiner failed, as for a refusal **[port]**.
        if heard.complete
            && let Some(name) = missing_map(&joined.guest, map_types)
        {
            if let Some((connection, guest)) = lobby.as_mut() {
                guest.connected(false, connection.as_mut()).map_err(|e| format!("{e:?}"))?;
            }
            return Err(super::room::missing_map_text(&name));
        }
        if heard.player_slot.is_some() {
            seats.clear();
            for player in 1..server::WORLD_PLAYERS {
                if let Some(seat) =
                    joined.guest.seat_of(player).filter(|s| s.human && s.slot != 0xff)
                {
                    seats.push((seat.slot, player));
                }
            }
        }
        if let Some((_, seed)) = heard.load {
            return Ok(Some(guest_loading(&joined.guest, seed)?));
        }
    }
    Ok(None)
}

/// The random map the host's options (0xa9) name, when it is none of `map_types` or one the port
/// makes otherwise (`room::made_otherwise`). The original would play its first map in place of
/// one it lacks (`AssignChecked` 00524b8f).
fn missing_map(guest: &Guest<'static>, map_types: &[String]) -> Option<String> {
    let options = guest.options().filter(|o| o.game_type == lobby::GAME_RANDOM_MAP)?;
    let name = String::from_utf8_lossy(guest_map::script_of(options.map)).into_owned();
    let here = map_types.iter().any(|m| m.eq_ignore_ascii_case(&name));
    let missing = !here || super::room::made_otherwise(&name);
    assert!(missing || here, "in the list");
    assert!(options.map.len() < 1 << 16, "a name");
    (missing && !name.is_empty()).then_some(name)
}

/// The note when the host never answered the connection requests.
pub const NO_ANSWER: &str = "the host did not answer";

/// The note when the host dismisses a joiner it had admitted, before the game loads.
pub const HOST_ENDED: &str = "the host ended the game";

/// The note when the host's lobby closed and nothing more comes from its game.
pub const HOST_GONE: &str = "the host closed its game before it loaded";

/// The note when the others load and this joiner was never told to.
pub const START_MISSED: &str =
    "the others are loading, but the host's start never reached this computer";

/// Whether the joiner's last connection request just went unanswered: waiting before, given up
/// now. Once, as the client reports it once and stops its timer.
fn gave_up(
    before: lockstep::original_join::Joining,
    now: lockstep::original_join::Joining,
) -> bool {
    use lockstep::original_join::Joining;
    let once = matches!(before, Joining::Waiting { .. }) && now == Joining::GaveUp;
    assert!(!once || before != now, "a change");
    assert!(!once || !matches!(now, Joining::Joined { .. }), "not admitted");
    once
}

/// What a joiner builds when the host starts loading with `seed`: the host's options and
/// blocks (kept for the process, as the game borrows them), and its own block.
fn guest_loading(guest: &Guest<'static>, seed: u32) -> Result<Loading, String> {
    let options = guest.options().ok_or("no game options before loading")?;
    let map = kept(options.map.to_vec());
    let options = GameOptions { map, ..options };
    let (_, own) = guest.seat().ok_or("not joined")?;
    let kinds = core::array::from_fn(|index| {
        let sent = guest.block(u8::try_from(index).expect("sixteen blocks"));
        sent.map_or(guest_map::NOT_SENT, |sent| guest_map::block(&sent))
    });
    let names = core::array::from_fn(|at| {
        let sent = guest.block(u8::try_from(at).expect("sixteen blocks"));
        sent.map_or_else(String::new, |sent| crate::lan_saves::name_of(sent.name))
    });
    assert!(u32::from(own) < 16, "one of the sixteen blocks");
    assert_eq!(options.map, map, "the map kept");
    Ok((options, (kinds, names), seed, own))
}

/// What [`build_of`] finds: the game, the person's world player, the people's, what a random
/// map's saves keep, and a file's people.
type Built = (Build, u8, u32, Option<Table>, Vec<Sitting>);

/// The game the options describe, the person's world player and the people's world players:
/// a random map as setup settings, or a scenario's or saved game's file, the one the host
/// `chosen` or else the one of its name in the user's folders. A scenario's people take the file's
/// players as `CreateGame` walks them (`original_lobby::file_players`); a saved game's have the
/// player of their name (`original_lobby::saved_players`), as in the port's own save
/// ([`resumed`]).
fn build_of(
    (here, downloads, chosen): (&Path, &Path, Option<&Path>),
    (options, (kinds, names), seed): (&GameOptions<'_>, (&Blocks, &Names), u32),
    own_block: u8,
    map_types: &[String],
) -> Result<Built, String> {
    if options.game_type == lobby::GAME_RANDOM_MAP {
        let game = guest_map::agreed(options, kinds, seed).ok_or("not a random map")?;
        let settings = settings_of(&game, map_types)?;
        let own = setup::world_player(&settings, own_block)
            .ok_or_else(|| format!("block {own_block} plays no world player"))?;
        let people = setup::humans(&settings);
        assert!(people & (1 << own) != 0, "the person is a person");
        let script = map_types.get(usize::from(settings.map_type)).map_or("", String::as_str);
        let table = Table::new(settings.clone(), script, names);
        return Ok((Build::Random(settings), own, people, Some(table), Vec::new()));
    }
    let saved = match options.game_type {
        lobby::GAME_SCENARIO => false,
        lobby::GAME_SAVED => true,
        other => return Err(format!("the host plays game type {other}, which the app does not")),
    };
    let name = String::from_utf8_lossy(options.map).into_owned();
    let folders = if saved { &[][..] } else { &SCENARIO_FOLDERS[..] };
    let named = |path: &&Path| path.file_name().is_some_and(|n| n.to_string_lossy() == name);
    let path = chosen
        .filter(named)
        .map(Path::to_owned)
        .into_iter()
        .chain(std::iter::once(downloads.join(&name)))
        .chain(folders.iter().map(|folder| here.join(folder).join(&name)))
        .find(|p| p.exists())
        .ok_or_else(|| format!("no {name:?} in the user's folders"))?;
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if saved && bytes.starts_with(&crate::lan_saves::MAGIC) {
        return resumed((path, &bytes), (kinds, names), own_block, map_types)
            .map(|(build, own, people, table)| (build, own, people, table, Vec::new()));
    }
    let block_kinds = kinds.map(|block| u32::from(block.kind));
    let players = if saved {
        by_name(&block_kinds, names, &bytes)?
    } else {
        lobby::file_players(&block_kinds, &free_blocks(&bytes)?)
    };
    let people = players.iter().flatten().fold(0u32, |mask, p| mask | (1 << p));
    let own = players
        .get(usize::from(own_block))
        .copied()
        .flatten()
        .ok_or_else(|| format!("block {own_block} plays none of {name:?}'s players"))?;
    // Only a scenario's players and blocks take the people's names (`CreateGame` 0052604f).
    let sitting = (0u8..)
        .zip(players.iter().filter(|_| !saved))
        .zip(&block_kinds)
        .filter_map(|((block, player), kind)| {
            let name = names.get(usize::from(block))?.clone();
            Some(Sitting { block, kind: *kind, player: (*player)?, name })
        })
        .collect();
    let build = if saved { Build::SavedGame(path) } else { Build::Scenario(path) };
    assert!(own >= 1, "player 0 is nature");
    assert_ne!(people & (1 << own), 0, "the person among the people");
    Ok((build, own, people, None, sitting))
}

/// The world player of each of the room's people in the saved game `bytes`, by name.
fn by_name(kinds: &[u32; 16], names: &Names, bytes: &[u8]) -> Result<[Option<u8>; 16], String> {
    let narrow = |name: &String| -> Vec<u8> {
        name.chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect()
    };
    let names = names.each_ref().map(narrow);
    let seated = |at: usize| [lobby::BLOCK_HUMAN, lobby::BLOCK_OBSERVER].contains(&kinds[at]);
    let people: [Option<&[u8]>; 16] =
        core::array::from_fn(|at| names.get(at).filter(|_| seated(at)).map(Vec::as_slice));
    let held = world_builder::scenario_game::player_names(bytes)?;
    let held: Vec<&[u8]> = held.iter().map(Vec::as_slice).collect();
    let players = lobby::saved_players(&people, &held);
    for (person, player) in people.iter().zip(&players) {
        if let (Some(person), None) = (person, player) {
            return Err(format!("{} is not in the saved game", String::from_utf8_lossy(person)));
        }
    }
    assert_eq!(people.iter().flatten().count(), players.iter().flatten().count(), "one each");
    assert!(players.iter().flatten().all(|player| *player >= 1), "nature is nobody's");
    Ok(players)
}

/// The game the port saved in `bytes` (`path`), resumed by the people in the blocks: each on
/// the player of their name, or a missing person's (`crate::lan_saves::Table::seats`).
fn resumed(
    (path, bytes): (PathBuf, &[u8]),
    (kinds, names): (&Blocks, &Names),
    own_block: u8,
    map_types: &[String],
) -> Result<(Build, u8, u32, Option<Table>), String> {
    let mut table = crate::lan_saves::resumable(bytes)
        .map_err(|e| format!("{} cannot be resumed: {e}", path.display()))?;
    // The script's number may differ between machines; its name does not.
    let script = map_types.iter().position(|m| m.eq_ignore_ascii_case(&table.script));
    let script = script.ok_or_else(|| format!("no map type {:?} here", table.script))?;
    table.settings.map_type = u16::try_from(script).map_err(|_| "too many map types")?;
    let seated =
        |kind: u8| [game::create_game::PERSON, game::create_game::SPECTATOR].contains(&kind);
    let people: Vec<crate::lan_saves::Seated> = (0u8..)
        .zip(names)
        .filter(|(at, _)| seated(kinds[usize::from(*at)].kind))
        .map(|(at, name)| (at, name.clone()))
        .collect();
    let players = table
        .players(&people)
        .map_err(|who| format!("{who} is one more than the saved game has people"))?;
    let own = people.iter().position(|p| p.0 == own_block).ok_or("this machine has no seat")?;
    let mask = players.iter().fold(0u32, |mask, player| mask | 1 << player);
    let table = table.seated(&people)?;
    let build = Build::Resumed(table.settings.clone(), path);
    assert_eq!(mask.count_ones() as usize, people.len(), "a player each");
    assert_eq!(mask & 1, 0, "nature is nobody's");
    Ok((build, players[own], mask, Some(table)))
}

/// The most people the scenario at `path` has players for; none when it does not read.
pub fn places_of(path: &Path) -> Option<u8> {
    let bytes = std::fs::read(path).ok()?;
    let places = free_blocks(&bytes).ok().map(|free| lobby::file_places(&free));
    assert!(places.is_none_or(|places| places >= 1), "its first player");
    assert!(places.is_none_or(|places| places <= 16), "a player a block");
    places
}

/// The app's setup settings for the random map a room agreed
/// (`lockstep::original_guest_map::agreed`), which travel to the process that plays it: the
/// map's script by name, the blocks' kinds, colours, teams and citizens, and the options, each
/// word in its range as the game takes it (`game::set_up::assign_checked`; the two that name
/// presets are held to their lists when the terms are read). `crate::skirmish::agreed` reads
/// the same game back from them. A block nobody sits in is closed, an open seat's too: the
/// room's hand-over makes both kind 4 at the start (`EELobbySlotToPlayer` 0067d613), and every
/// original and NeoEE game's save has them so. Nobody starts with a civilization: the room has none, and the
/// original gives none until a purchase in play. Every person is ready: a WON room's host sets
/// the byte in the block of each one it lets in, its own too, and sends that block to everyone
/// (`EEHost::HandleClientConnectionRequest` 004c26ff, at 004c2c29).
pub fn settings_of(game: &Agreed<'_>, map_types: &[String]) -> Result<Settings, String> {
    let script = String::from_utf8_lossy(game.map).into_owned();
    let map_type = map_types
        .iter()
        .position(|m| m.eq_ignore_ascii_case(&script))
        .ok_or_else(|| super::room::missing_map_text(&script))?;
    if game.map_size > game::agreed::SIZE_MAX {
        return Err(format!("map size {} is none of the generator's", game.map_size));
    }
    let nobody = setup::NO_CIVILIZATION;
    let empty = Slot { kind: Kind::Closed, civilization: nobody, colour: 0, team: 0 };
    let mut slots = [empty; setup::SLOTS];
    let mut extras = setup::Extras::default();
    for (at, block) in game.blocks.iter().enumerate() {
        let kind = match block.kind {
            game::create_game::PERSON => Kind::Human,
            game::create_game::SPECTATOR => Kind::Observer,
            game::create_game::COMPUTER => Kind::Computer,
            _ => continue,
        };
        let slot = slots.get_mut(at).ok_or("a player past the sixteen blocks")?;
        *slot = Slot { kind, civilization: nobody, colour: block.colour, team: block.team };
        let most = u32::from(setup::CITIZENS_MAX);
        extras.citizens[at] = u8::try_from(block.citizens.min(most)).expect("a few");
        extras.ready[at] = kind.person();
    }
    for (check, on) in [
        (Check::RevealMap, game.reveal_map),
        (Check::TeamIslands, game.custom_civilizations),
        (Check::LockTeams, game.lock_teams),
        (Check::CheatCodes, game.cheat_codes),
    ] {
        extras.checks[check.index()] = on;
    }
    let words = game::set_up::assign_checked(game.words(), u32::MAX, u32::MAX);
    let byte = |word: u32, most: u32| u8::try_from(word.min(most)).expect("a byte");
    let settings = Settings {
        slots,
        map_type: u16::try_from(map_type).map_err(|_| "too many map types")?,
        map_size: byte(words[3], 5),
        epoch_start: byte(words[4], u32::from(setup::RANDOM_EPOCH)),
        epoch_end: byte(words[5], u32::from(setup::EPOCHS) - 1),
        resources: byte(words[6], 63),
        victory: game.victory,
        wonders: byte(words[8], u32::from(game::victory::WONDERS_MAX)),
        population_limit: words[7],
        variant: byte(words[2], 63),
        difficulty: byte(words[9], 2),
        speed: byte(words[0], 3),
        seed: game.seed,
        extras,
    };
    assert!(settings.slots.iter().all(|s| s.colour < setup::COLOURS), "colours in range");
    assert_eq!(Settings::parse(&settings.encode()).as_ref(), Ok(&settings), "settings that travel");
    Ok(settings)
}

/// The 0x5d's seed: any value every peer receives; the clock gives a new game each time.
fn seed_from_clock() -> u32 {
    // A test plays a failed game again by its seed, one of several by their seeds in order.
    #[cfg(test)]
    if let Some(seed) = seed_again() {
        return seed;
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.subsec_nanos() ^ u32::try_from(d.as_secs() & 0xffff_ffff).unwrap_or(0));
    let seed = nanos & 0x7fff_ffff;
    assert!(seed < 1 << 31, "a generator seed");
    assert_eq!(seed & 0x8000_0000, 0, "the top bit clear");
    seed
}

/// The next seed `EE_PARTY_GAME` lists, by commas, for a test that plays several games; the last
/// one serves every game after it. `None` without the variable.
#[cfg(test)]
fn seed_again() -> Option<u32> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static PLAYED: AtomicUsize = AtomicUsize::new(0);
    let text = std::env::var("EE_PARTY_GAME").ok()?;
    let seeds: Vec<u32> = text.split(',').filter_map(|s| s.trim().parse().ok()).collect();
    let at = PLAYED.fetch_add(1, Ordering::Relaxed);
    let seed = *seeds.get(at).or(seeds.last())?;
    assert!(at < 1 << 16, "a test's games");
    assert!(seed < 1 << 31, "a generator seed");
    Some(seed)
}

/// Each player's custom chat recipients from a scenario's players chunk (the byte after each
/// stance, `scenario::players::Player::chat_custom`), into `recipients` by player index.
pub fn scenario_recipients(
    bytes: &[u8],
    recipients: &mut [u32; lockstep::original_chat::PLAYERS],
) -> Result<(), String> {
    let parsed = scenario::Scenario::parse(bytes).map_err(|e| format!("scenario: {e:?}"))?;
    let chunk = parsed.chunks().flatten().find(|c| c.kind == scenario::ChunkKind::Players);
    let Some(chunk) = chunk else { return Err("no players chunk".to_owned()) };
    let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
    chunk.read_into(&mut body).map_err(|e| format!("players chunk: {e:?}"))?;
    let mut found = |player: scenario::players::Player<'_>| {
        if let Some(slot) = recipients.get_mut(player.index as usize) {
            *slot = player.chat_custom;
        }
    };
    scenario::players::read(&body, &mut found, &mut |_| {})
        .map_err(|e| format!("players chunk: {e:?}"))?;
    assert!(!body.is_empty(), "a chunk was read");
    assert!(recipients.iter().all(|r| *r <= lockstep::original_chat::CUSTOM_ALL), "17 bits");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A joiner whose requests all go unanswered gives up once (`NESynchronousClient::Main`
    /// lle:100526f0: the request, again after 10 s, then every 5 s, then the report of 0): its
    /// requests are stepped through with no answer and [`gave_up`] holds at the last step
    /// alone.
    #[test]
    fn a_joiner_with_no_answer_gives_up_once() {
        use lockstep::original_join::Step;
        let config = original_guest::Config {
            name: b"Al",
            version: won_join::NEOEE_VERSION,
            content: won_join::NEOEE_CONTENT,
            behind_firewall: false,
            attempts: 2,
            neoee: true,
        };
        let mut guest = Guest::new(config);
        let mut reports = 0;
        let mut steps = Vec::new();
        for elapsed in [0, 10_000, 5_000, 5_000] {
            let before = guest.joining();
            let mut out = Datagrams::default();
            steps.push(guest.elapse(elapsed, &mut out));
            reports += u32::from(gave_up(before, guest.joining()));
        }
        assert_eq!(steps, [Step::Send, Step::Send, Step::Done, Step::Done]);
        assert_eq!(reports, 1, "reported once");
    }

    /// A joiner whose start stays out: a host that is only slow, or whose lobby closed while its
    /// game still writes, is waited for; one that is gone is not, nor one whose others have been
    /// loading for a while without this joiner.
    #[test]
    fn a_joiner_waits_for_a_slow_host_only() {
        use std::time::{Duration, Instant};
        let (short, long) = (PATIENCE / 2, PATIENCE * 2);
        let mut waiting = Waiting::default();
        assert_eq!(waiting.over(long, PATIENCE), None, "the lobby is open");
        waiting.closed = true;
        assert_eq!(waiting.over(short, PATIENCE), None, "the host still writes");
        assert_eq!(waiting.over(long, PATIENCE), Some(HOST_GONE));
        let mut waiting = Waiting { closed: false, left_behind: Some(Instant::now()) };
        assert_eq!(waiting.over(Duration::ZERO, PATIENCE), None, "its own may still come");
        std::thread::sleep(Duration::from_millis(3));
        let brief = Duration::from_millis(2);
        assert_eq!(waiting.over(Duration::ZERO, brief), Some(START_MISSED));
        waiting.left_behind = None;
        assert_eq!(waiting.over(Duration::ZERO, brief), None);
    }

    /// A closed block, as a room hands over each one nobody sits in.
    const CLOSED: Block = Block { kind: 4, ..Block::OPEN };

    /// The original's options for a random map become the app's settings: the script by name
    /// without case, the seated blocks in order (a person, a computer, an observer) with their
    /// teams and citizens and no civilization, the rest closed; and the settings, sent and read
    /// back, are the very game the room agreed. Words out of range are put back as the original
    /// puts them.
    #[test]
    fn a_rooms_random_map_is_the_apps_settings() {
        let types = vec!["Continental".to_owned(), "Highlands".to_owned()];
        let options = GameOptions {
            map: b"highlands.rmv",
            ending_epoch: 9,
            starting_epoch: 14,
            unit_limit: 0,
            resources: 2,
            variant: 2,
            speed: 3,
            lock_teams: 1,
            custom_civilizations: 1,
            ..BASE_OPTIONS
        };
        let block =
            |kind, colour, team, citizens| Block { kind, colour, team, citizens, local: false };
        let mut blocks = [CLOSED; BLOCKS];
        blocks[0] = block(1, 4, 1, 5);
        blocks[1] = block(0, 0, 3, 12);
        blocks[3] = block(2, 5, 0, 7);
        let game = guest_map::agreed(&options, &blocks, 77).unwrap();
        let settings = settings_of(&game, &types).unwrap();
        // An open seat is closed as the game starts, so the save's header has none.
        blocks[2] = Block::OPEN;
        let open = guest_map::agreed(&options, &blocks, 77).unwrap();
        assert_eq!(settings_of(&open, &types).unwrap(), settings, "an open seat is closed");
        assert_eq!((settings.map_type, settings.seed, settings.epoch_end), (1, 77, 9));
        assert_eq!(settings.population_limit, 0, "a limit of 0, as sent");
        let kinds_of: Vec<Kind> = settings.slots.iter().map(|s| s.kind).collect();
        assert_eq!(&kinds_of[..4], &[Kind::Human, Kind::Computer, Kind::Closed, Kind::Observer]);
        assert_eq!(settings.extras.citizens[..2], [5, 12], "the room's citizens");
        assert_eq!(settings.extras.ready[..4], [true, false, false, true], "the people");
        assert!(settings.slots.iter().all(|s| s.civilization == setup::NO_CIVILIZATION));
        assert_eq!(setup::world_player(&settings, 3), Some(3), "the third playing seat");
        let sent = Settings::parse(&settings.encode()).unwrap();
        let read = crate::skirmish::agreed(&sent, b"highlands");
        assert_eq!(read, game, "the same game");
        let past = GameOptions { ending_epoch: 14, starting_epoch: 3, unit_limit: 5000, ..options };
        let past = guest_map::agreed(&past, &blocks, 77).unwrap();
        let settings = settings_of(&past, &types).unwrap();
        assert_eq!((settings.epoch_end, settings.population_limit), (3, 200));
        let missing = Agreed { map: b"islands", ..game };
        assert!(settings_of(&missing, &types).is_err(), "no such script");
        assert_the_hosts_map_or_none(&options, &blocks, &types);
        assert!(settings_of(&Agreed { map_size: 6, ..game }, &types).is_err(), "no such size");
    }

    /// Seven people and three computers in ten blocks, as a NeoEE room of ten rows starts them, a
    /// person in the ninth row: two people in one colour (an original host's blocks 3 and 9 start
    /// so) and a team past the port's own form's.
    fn ten() -> [Block; BLOCKS] {
        use game::create_game::{COMPUTER, PERSON};
        let mut blocks = [CLOSED; BLOCKS];
        for (at, block) in blocks.iter_mut().take(10).enumerate() {
            let kind = if [2, 5, 9].contains(&at) { COMPUTER } else { PERSON };
            let team = [0, 1, 1, 2, 2, 0, 5, 5, 6, 6][at];
            let colour = if at == 8 { 1 } else { u8::try_from(at).unwrap() };
            *block = Block { kind, colour, team, citizens: 5, local: false };
        }
        blocks
    }

    /// A game of ten is taken whole: every block's kind, colour, team and citizens, sent and read
    /// back; the person in the ninth row plays world player 9 among the seven people, under their
    /// own name; and the game's saves keep all ten.
    #[test]
    fn ten_blocks_are_ten_players() {
        let types = vec!["Continental".to_owned()];
        let options = GameOptions { map: b"Continental", ..BASE_OPTIONS };
        let blocks = ten();
        let game = guest_map::agreed(&options, &blocks, 77).unwrap();
        let settings = settings_of(&game, &types).unwrap();
        assert_eq!(crate::skirmish::agreed(&settings, b"Continental"), game, "the same game");
        assert_eq!(setup::world_player(&settings, 8), Some(9), "the ninth row's person");
        assert_eq!(setup::humans(&settings), 0b11_1011_0110, "seven people");
        assert_eq!(setup::humans(&settings).count_ones(), 7);
        let names: Names = core::array::from_fn(|at| format!("Person {at}"));
        let here = Path::new("nowhere");
        let built =
            build_of((here, here, None), (&options, (&blocks, &names), 77), 8, &types).unwrap();
        assert_eq!((built.0, built.1), (Build::Random(settings.clone()), 9));
        let table = built.3.unwrap();
        assert_eq!(table.world_names().last(), Some(&(9, "Person 8".to_owned())));
        assert_eq!(table.world_names().len(), 7, "a name a person");
        let file = table.front(b"EELBsave");
        assert_eq!(crate::lan_saves::split(&file).unwrap().0, Some(table), "kept with a save");
    }

    /// The options name the map as an original host's list has it (`FUN_0067d925`): its script's
    /// file name without `.rmv`, in the file's own case. The joiner plays that script whatever
    /// the case, or says which one it lacks; it never plays another.
    fn assert_the_hosts_map_or_none(
        options: &GameOptions<'_>,
        blocks: &[Block; BLOCKS],
        types: &[String],
    ) {
        for map in [&b"Highlands"[..], b"highlands", b"HIGHLANDS.RMV"] {
            let sent = guest_map::agreed(&GameOptions { map, ..*options }, blocks, 77).unwrap();
            assert_eq!(settings_of(&sent, types).unwrap().map_type, 1);
        }
        for map in [&b"Hochland"[..], b"Highland", b""] {
            let sent = guest_map::agreed(&GameOptions { map, ..*options }, blocks, 77).unwrap();
            let why = settings_of(&sent, types).unwrap_err();
            assert!(why.contains(std::str::from_utf8(map).unwrap()), "{why}");
        }
    }

    /// One agreed game, two ways: as the app builds a LAN room's (its settings sent as text,
    /// the skirmish, the simulation and the computer players beside the people) and as the
    /// headless tools build it (`cargo lan won-join`: `world_builder::agreed_game::Game`).
    /// Before tick zero and after three hundred ticks the checksum, the generator and every
    /// player's settings are the same. Two rooms that differ in resources, teams, epochs, speed,
    /// limit, variant, difficulty, citizens and boxes, one with an observer; and a room of ten.
    /// Skipped without the user's files.
    #[test]
    fn the_app_and_the_tools_start_the_same_game() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join(crate::skirmish::SCRIPTS).exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let block = |kind, team, citizens| Block { kind, team, citizens, ..Block::OPEN };
        let mut first = [Block::OPEN; BLOCKS];
        first[0] = block(game::create_game::PERSON, 1, 5);
        first[1] = block(game::create_game::COMPUTER, 1, 8);
        first[2] = block(game::create_game::COMPUTER, 0, 3);
        let mut second = [Block::OPEN; BLOCKS];
        second[0] = block(game::create_game::PERSON, 0, 5);
        second[1] = block(game::create_game::SPECTATOR, 0, 0);
        second[3] = block(game::create_game::COMPUTER, 2, 5);
        second[4] = block(game::create_game::COMPUTER, 2, 5);
        let standard = GameOptions {
            map: b"Continental.rmv",
            variant: 2,
            resources: 2,
            starting_epoch: 1,
            ending_epoch: 6,
            unit_limit: 300,
            wonders: 3,
            ..BASE_OPTIONS
        };
        let deathmatch = GameOptions {
            map: b"plains.rmv",
            resources: 4,
            starting_epoch: 14,
            ending_epoch: 12,
            speed: 3,
            unit_limit: 3500,
            difficulty: 2,
            map_size: 0,
            variant: 1,
            reveal: 1,
            lock_teams: 1,
            custom_civilizations: 1,
            victory: 0,
            ..BASE_OPTIONS
        };
        let crowd = GameOptions { map_size: 4, ..standard };
        let told = |world: &game::world::World<'_>| {
            let players: Vec<_> = (0..world.player_count())
                .map(|p| {
                    let state = world.player(p).unwrap();
                    let epochs = (state.epoch, world.starting_epoch(p), world.highest_epoch(p));
                    let wars: Vec<bool> =
                        (0..world.player_count()).map(|other| world.at_war(p, other)).collect();
                    (state.stockpile, state.defeated, epochs, world.civilization_points(p), wars)
                })
                .collect();
            let caps: Vec<_> = (1..world.player_count()).map(|p| world.population_cap(p)).collect();
            (world.checksum(), world.random_state(), world.speed(), world.options(), players, caps)
        };
        let types = crate::skirmish::map_types(&root);
        let choices = crate::skirmish::choices(&root).unwrap();
        let mut starts = Vec::new();
        for (options, blocks, seed) in
            [(standard, first, 4242), (deathmatch, second, 31_337), (crowd, ten(), 99)]
        {
            let game = guest_map::agreed(&options, &blocks, seed).unwrap();
            let sent = settings_of(&game, &types).unwrap().encode();
            let settings = Settings::parse(&sent).unwrap();
            let skirmish = crate::skirmish::build(&root, &settings, &choices).unwrap();
            let (sim, data, _) = crate::sim::Sim::for_random(&root, skirmish).unwrap();
            let (mut sim, data) = (sim.unwrap(), data.unwrap());
            sim.set_weather(false, true);
            let (difficulty, map) = (sim.difficulty(), sim.map_characteristics());
            let resources = sim.resources_preset();
            let mut ours = sim.world().unwrap();
            let people = setup::humans(&settings);
            let mut ours_ai = crate::sim::computers_for((&ours, &data), people, difficulty);
            ours_ai.set_map_characteristics(map);
            ours_ai.set_resources(resources);

            let mut headless = world_builder::agreed_game::Game::build(&root, &game).unwrap();
            assert_eq!(headless.terms.people(), people, "the same people");
            let (mut theirs, mut theirs_ai) = headless.start().unwrap();
            assert_eq!(told(&ours), told(&theirs), "before tick zero");
            starts.push(told(&ours));
            for tick in 1..=300 {
                ours.step_with(&mut |w| ours_ai.step(w));
                theirs.step_with(&mut |w| theirs_ai.step(w));
                assert_eq!(ours.random_state(), theirs.random_state(), "tick {tick}");
            }
            assert_eq!(told(&ours), told(&theirs), "after three hundred ticks");
        }
        assert_ne!(starts[0].2, starts[1].2, "two speeds");
        assert_ne!(starts[0].5, starts[1].5, "two limits");
        assert_ne!(starts[0].4[1].0, starts[1].4[1].0, "two presets");
    }
}
