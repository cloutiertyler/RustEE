//! The LAN game in play over the original's protocol, once the world is built
//! (`notes/neoee_host.md` 4 and 5, `notes/neoee_join.md` 5 to 7): what `cargo lan
//! won-serve`
//! and `cargo lan won-join` do headless, inside the app's frame.
//!
//! - The host runs every communications tick it sends (its checksum first, reported to its own
//!   vote), its person's orders and chat going in as the host's inputs (slot 0xfe);
//!   a client's pause request toggles the pause; a removal goes to everyone in a tick.
//! - A joiner answers each tick's checksum when asked, runs the tick's inputs and physics
//!   ticks, and sends its person's orders as the original's client does, within its rate
//!   limit (`lockstep::original_guest_orders`). A host silent for 25 s is lost and the
//!   election follows (`lockstep::original_guest_migration`): the joiner reconnects to the
//!   chosen peer, plays on alone, or hosts the others with the world it was playing
//!   (`Server::migrated`).
//!
//! Every communications tick runs on the world through `lockstep::original_feed`, its physics
//! ticks one at a time at their rate (`won::playing::owed`); its chat and chat audiences become
//! the notes the person is told (`crate::won::peer::Note`).

use super::game::{Link, Started};
use crate::tape::Log;
use crate::won::peer::{Asked, Note};
use game::command::Action;
use game::parity::OriginalCounters;
use game::world::World;
use lan::game::Hosted;
use lan::history::{History, Sum};
use lockstep::Players;
use lockstep::original_chat::{SELECT_CHAT_TYPE, SELECT_CUSTOM_PLAYER};
use lockstep::original_engine::FROM_HOST;
use lockstep::original_feed::{Event, Feed};
use lockstep::original_game::IN_GAME_CHAT;
use lockstep::original_guest::{self, Guest, Outbox as Datagrams};
use lockstep::original_guest_migration::{Lost, Quiet, Silence, Step};
use lockstep::original_guest_orders::{Limiter, Orders};
use lockstep::original_lobby::{self as lobby, PlayerInformation};
use lockstep::original_messages::{self as messages, Fields};
use lockstep::original_migration::{Outcome, Seat};
use lockstep::original_room::saved::{character, narrowed};
use lockstep::original_server::{self as server, Config, Heard, Phase, Server};
use lockstep::original_won_join as won_join;
use lockstep::replay_network::Step as Made;
use lockstep::wire::Removal;
use owed::{Held, Next, Owed};

mod owed;

/// The most messages one frame sends of the person's.
const MESSAGES_PER_FRAME: u32 = 8;
/// The most datagrams a joiner reads in one frame.
const DATAGRAMS_PER_FRAME: u32 = 64;
/// The players the chat audiences are kept for: the world's slot and sixteen.
const AUDIENCES: usize = 17;
/// The longest chat line sent, in characters.
const CHAT_CHARACTERS_MAX: usize = 120;

/// The game over the original's protocol on this peer.
pub struct Playing {
    link: Link,
    feed: Box<Feed>,
    orders: Box<Orders>,
    limiter: Limiter,
    told_loaded: bool,
    silence: Silence,
    lost: Option<Lost>,
    /// The tick and the wait id of the last save request this joiner made ([`new_save`]).
    saved: Option<(u32, u32)>,
    /// What the host granted and the world has not run yet.
    owed: Owed,
    /// Communications ticks whose checksums everyone agreed on (the host's count).
    pub agreed: u32,
    /// Ticks checksummed and answered or voted on.
    pub checksummed: u32,
    /// Saves this host asked every peer for, which number its requests' wait ids.
    saves_asked: u32,
    /// Each player's chat type and custom recipients, as their messages set them.
    audiences: [(u8, u32); AUDIENCES],
    /// The person's chat type and custom recipients as last sent (the type's at first 0, the
    /// recipients the file's), which the next audience is compared with.
    sent: (u8, u32),
    /// The world's players (`DAT_009183cc`), past which no box is sent.
    players: u8,
    /// The person's civilization requests, to go with the next frame's messages.
    requests: Vec<Vec<u8>>,
    /// The line a refused civilization request puts on every chat log (string 0x7c63).
    refusal: String,
    /// What arrived while the game was built, for the first frame.
    progress: super::progress::Progress,
    over: bool,
    /// What the lobby says of a host lost before the game began (`Started::dissolved`).
    dissolved: Option<String>,
    /// Once this peer leaves: how often its last tick went again.
    leaving: Option<u32>,
    /// The network slots whose orders were not run, as nobody plays from them, a bit each:
    /// each is told of once.
    unlinked: u32,
    /// What the network made the game do, while it is recorded (`crate::tape`).
    log: Option<Log>,
}

impl std::fmt::Debug for Playing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        assert!(self.feed.own >= 1, "the person plays a world player");
        f.debug_struct("Playing")
            .field("link", &self.link)
            .field("owed", &self.owed)
            .finish_non_exhaustive()
    }
}

impl Playing {
    /// The game `started` once its world is built, the scenario's load having run `loaded`
    /// physics ticks past the world's own (the checksum's term) and the dump's count
    /// `run_loaded` (`OriginalCounters`).
    pub fn new(started: Started, (loaded, run_loaded): (u32, u32)) -> Playing {
        let recipients = started.chat_recipients();
        let mut feed = Box::<Feed>::default();
        feed.own = started.own;
        (feed.loaded, feed.run_loaded) = (loaded, run_loaded);
        feed.people = started.people;
        assert!(feed.people > 0, "somebody plays");
        for (slot, player) in &started.seats {
            feed.seat(*slot, *player);
        }
        let silence = match &started.link {
            Link::Guest { joined, .. } => joined.guest.silence(),
            Link::Host { .. } => Silence::default(),
        };
        let playing = Playing {
            link: started.link,
            feed,
            orders: Box::default(),
            limiter: Limiter::default(),
            told_loaded: false,
            silence,
            lost: None,
            saved: None,
            owed: Owed::default(),
            agreed: 0,
            checksummed: 0,
            saves_asked: 0,
            audiences: recipients.map(|r| (0, r)),
            sent: (0, recipients[usize::from(started.own).min(AUDIENCES - 1)]),
            players: 0,
            requests: Vec::new(),
            refusal: String::new(),
            progress: started.progress,
            over: false,
            dissolved: started.dissolved,
            leaving: None,
            unlinked: 0,
            log: None,
        };
        assert!(playing.feed.own >= 1, "the person plays a world player");
        assert!(!playing.told_loaded, "loaded once the world runs");
        playing
    }

    /// Takes up the person's selection and formation of the saved game `world` was built from.
    pub fn resume(&mut self, world: &World<'_>) {
        let own = self.feed.own;
        let (formations, _) = world.group_formations(own);
        let formation = u8::try_from(formations[0]).expect("a formation's type");
        self.orders.resume(world.selection(own), formation);
        assert_eq!(self.orders.selected(), world.selection(own), "as every peer has it");
        assert!(!self.told_loaded, "before the game starts");
    }

    /// Every player's selection and saved groups as the messages left them.
    pub fn selections(&self) -> &lockstep::original_orders::Selections {
        assert!(self.feed.own >= 1, "a world player");
        self.feed.selections()
    }

    /// The person's world player.
    pub fn own(&self) -> u8 {
        assert!(self.feed.own >= 1, "a world player");
        self.feed.own
    }

    /// Whether the host is changing: elected, and its restart not yet run here
    /// (`Feed::migrating`).
    pub fn migrating(&self) -> bool {
        assert!(self.feed.own >= 1, "a world player");
        self.feed.migrating
    }

    /// One frame at `now_ms`: the person's `actions`, chat `lines` and chat `audience` go out,
    /// and whatever arrived is played into `world`, with `players` thinking inside each
    /// physics tick. What the person should be told.
    pub fn step(
        &mut self,
        now_ms: u64,
        (world, players): (&mut World<'_>, &mut dyn Players),
        (actions, lines): (&[Action], &[&str]),
        audience: Option<(u8, u32)>,
    ) -> Vec<Note> {
        if self.over {
            return Vec::new();
        }
        let before = world.tick();
        let mut notes = Vec::new();
        self.players = world.players_in_use();
        self.link.pump_lobby();
        let slot = self.slot();
        // A `Select` of another player's unit is a look (`Orders::set_player`).
        self.orders.set_player(self.feed.own);
        let mut rest = actions;
        while let Some(first) = rest.first() {
            let (select, action) = lockstep::original_encode::as_original(world, *first);
            let (taken, pushed) = match select {
                Some(unit) => (1, self.orders.push_on(unit, &action, slot)),
                None => self.orders.push_run(rest, slot),
            };
            rest = &rest[taken..];
            if let Err(error) = pushed {
                eprintln!("an order not sent: {action:?}: {error:?}");
            }
        }
        self.orders.forget_gone(&|id| world.unit(id).is_some_and(|u| u.alive));
        let mut said = std::mem::take(&mut self.requests);
        // The audience first: a line said in the frame that chose it is heard by it. The
        // original sends each as it happens, and Return closes the form, so none is chosen
        // after the line.
        if let Some((kind, custom)) = audience {
            said.extend(self.audience_messages(slot, kind, custom));
        }
        said.extend(self.chat_messages(slot, lines));
        match &self.link {
            Link::Host { .. } => self.host_frame(now_ms, (world, players), &said, &mut notes),
            Link::Guest { .. } => self.guest_frame(now_ms, (world, players), &said, &mut notes),
        }
        self.run_owed(now_ms, (world, players), &mut notes);
        self.over = notes.iter().any(Note::ends);
        assert!(world.tick() >= before, "game time never runs backward");
        assert!(notes.len() < 1 << 16, "a frame's notes");
        notes
    }

    /// The network slot the person's messages come from: the host's 0xfe, a joiner's own.
    fn slot(&self) -> u8 {
        let slot = match &self.link {
            Link::Host { .. } => FROM_HOST,
            Link::Guest { joined, .. } => joined.guest.seat().map_or(lobby::NO_SLOT, |s| s.0),
        };
        assert!(slot != 0 || matches!(self.link, Link::Guest { .. }), "the host is 0xfe");
        slot
    }

    /// The person's chat lines as in-game chat (0x7d, `EEMInGameChat`: the line's bytes, as
    /// `original_messages::encode_text` writes a string, which holds no zero) from `slot`.
    fn chat_messages(&self, slot: u8, lines: &[&str]) -> Vec<Vec<u8>> {
        let mut said = Vec::new();
        for line in lines {
            let line = chat_bytes(line);
            if line.is_empty() {
                continue;
            }
            let Ok(fields) = Fields::new(IN_GAME_CHAT, slot, &[]) else { continue };
            let mut out = [0u8; 512];
            if let Ok(length) = messages::encode_text(&fields, &[], &line, &mut out) {
                said.push(out[..length as usize].to_vec());
            }
        }
        assert!(said.len() <= lines.len(), "a message a line at most");
        said
    }

    /// Each player's custom chat recipients at the start, a bit each by player.
    pub fn recipients(&self) -> [u32; AUDIENCES] {
        let recipients = self.audiences.map(|(_, custom)| custom);
        assert_eq!(recipients.len(), AUDIENCES, "a player each");
        assert!(self.feed.own >= 1, "the person plays a world player");
        recipients
    }

    /// The person's chat audience: its chat type (0xa1, `EEMSelectPlayerChatType`) when it
    /// changed (a radio button's click, 005c23b7), and a custom recipient message (0xa2) for each
    /// other player of the world whose box differs from what was sent
    /// (`EEUIEDSOKButton::ProcessEvent` 005c5995, from player 1 below `DAT_009183cc`, skipping
    /// the person). The diplomacy form's OK sends no 0xa1, so every such message is counted
    /// in the checksum's inputs as the original's are.
    fn audience_messages(&mut self, slot: u8, kind: u8, custom: u32) -> Vec<Vec<u8>> {
        let mut said = Vec::new();
        let mut write = |fields: Result<Fields, messages::Error>| {
            let mut out = [0u8; 32];
            if let Some(length) = fields.ok().and_then(|f| messages::encode(&f, &mut out).ok()) {
                said.push(out[..length as usize].to_vec());
            }
        };
        if kind != self.sent.0 {
            write(Fields::new(SELECT_CHAT_TYPE, slot, &[u32::from(kind)]));
        }
        let changed = boxes_changed(self.sent.1, custom, (self.feed.own, self.players));
        for player in
            (1..u32::try_from(AUDIENCES).expect("a few")).filter(|p| changed >> p & 1 == 1)
        {
            let flag = u32::from(custom & (1 << player) != 0);
            write(Fields::new(SELECT_CUSTOM_PLAYER, slot, &[player, flag]));
        }
        self.sent = (kind, self.sent.1 ^ changed);
        assert!(said.len() <= AUDIENCES, "a message a player at most");
        said
    }
}

/// This peer's checksum of tick `number` for the record, with the terms the world and the feed
/// hold, which say whether the units, the draws or the messages differ.
fn sum(world: &World<'_>, (number, value): (u32, u32), counters: OriginalCounters) -> Sum {
    // The tick as the original counts it (`EEPhysics+0x80`), for laying both logs side by side.
    let world_tick = world.tick().wrapping_add(counters.physics_ticks_loaded);
    let (random, messages) = (world.random_state(), counters.messages);
    let sum = Sum { number, world_tick, value, random, messages };
    assert_eq!((sum.number, sum.value), (number, value), "the tick's");
    sum
}

/// The out-of-sync dump a communications tick asks for, before its inputs as the checksum
/// (`WriteOutOfSyncDump_00545ebf` with 1, `game::oos_dump`), written as the original names
/// it (`OOS YYYY.MM.DD - HHh.MMm.SSs.log`, its time the local one) where the
/// screenshots go, with the original's text-mode line ends.
fn write_dump(world: &World<'_>, counters: OriginalCounters) {
    let mut text = String::new();
    let mut room = vec![0; game::oos_dump::ROOM_BYTES];
    if world.write_out_of_sync_dump(counters, &mut room, &mut text).is_err() {
        return;
    }
    assert!(text.ends_with("*******\n"), "the trailer last");
    let name = dump_name(crate::quick_save::now());
    let path = dump_folder().join(&name);
    match std::fs::write(&path, text.replace('\n', "\r\n")) {
        Ok(()) => eprintln!("out-of-sync dump: {}", path.display()),
        Err(error) => eprintln!("out-of-sync dump {}: {error}", path.display()),
    }
    assert!(name.starts_with("OOS "), "the original's name");
}

/// What the network did up to tick `number`, found out of sync ([`History::report`]), to a file
/// named as the dump and beside it, with everyone's value of the tick in the log **[port]**.
fn write_history(history: &History, number: u32) {
    eprint!("{}", history.values(number));
    let name = dump_name(crate::quick_save::now()).replace("OOS ", "OOS network ");
    let path = dump_folder().join(&name);
    match std::fs::write(&path, history.report(number)) {
        Ok(()) => eprintln!("out-of-sync network log: {}", path.display()),
        Err(error) => eprintln!("out-of-sync network log {}: {error}", path.display()),
    }
    assert!(name.starts_with("OOS network "), "told from the dump");
    assert!(name.ends_with(".log"), "a log");
}

/// Where the dumps go: with the screenshots, or out of the source tree in a test.
fn dump_folder() -> std::path::PathBuf {
    let shots = crate::screenshots::folder(std::path::Path::new("."));
    let folder = if cfg!(test) { std::env::temp_dir() } else { shots };
    assert!(!folder.as_os_str().is_empty(), "a folder");
    folder
}

/// The dump's file name for `seconds` since 1970 (00545ebf: `"OOS %4d.%02d.%02d - %02dh.%02dm.
/// %02ds.log"` of the time of day), the civil date from the day count.
fn dump_name(seconds: u64) -> String {
    let (days, of_day) = (seconds / 86_400, seconds % 86_400);
    // Days to a civil date (the proleptic Gregorian calendar's eras of 146,097 days).
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let of_era = shifted % 146_097;
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 { month_index + 3 } else { month_index - 9 };
    let year = era * 400 + year_of_era + u64::from(month <= 2);
    let (hour, minute, second) = (of_day / 3600, of_day / 60 % 60, of_day % 60);
    assert!((1..=12).contains(&month), "a month");
    assert!((1..=31).contains(&day), "a day of the month");
    format!("OOS {year:4}.{month:02}.{day:02} - {hour:02}h.{minute:02}m.{second:02}s.log")
}

/// The boxes the diplomacy form's OK sends an 0xa2 for (`EEUIEDSOKButton::ProcessEvent`
/// 005c5995), a bit each by player: those whose box `custom` differs from the flag `sent`, among
/// players 1 below `players` (`DAT_009183cc`) but the person `own`.
fn boxes_changed(sent: u32, custom: u32, (own, players): (u8, u8)) -> u32 {
    let players = u32::from(players).min(u32::try_from(AUDIENCES).expect("a few players"));
    let rows = ((1u32 << players) - 1) & !1 & !(1u32 << own);
    let changed = (sent ^ custom) & rows;
    assert!(changed & 1 == 0, "never the world's row");
    assert!(changed >> own & 1 == 0, "never the person's own row");
    changed
}

/// A chat line as the original's strings hold it, a byte a character in code page 1252
/// (`UWideString::Export` writes its bytes to the first zero), cut to the longest sent.
fn chat_bytes(line: &str) -> Vec<u8> {
    let characters = line.chars().filter(|c| *c != '\0').take(CHAT_CHARACTERS_MAX);
    let bytes: Vec<u8> = characters.map(narrowed).collect();
    assert!(bytes.len() <= CHAT_CHARACTERS_MAX, "a bounded line");
    assert!(!bytes.contains(&0), "no end inside it");
    bytes
}

/// [`chat_bytes`] read back.
fn chat_text(bytes: &[u8]) -> String {
    let wide = bytes.iter().map(|byte| char::from_u32(u32::from(character(*byte))));
    let text: String = wide.map(|c| c.unwrap_or('?')).collect();
    assert_eq!(text.chars().count(), bytes.len(), "a character a byte");
    assert!(text.len() >= bytes.len(), "nothing lost");
    text
}

/// A chat or chat-audience message from world player `player`: a line heard, or the player's
/// audience changed.
fn told_message(
    audiences: &mut [(u8, u32); AUDIENCES],
    (player, message): (u8, &[u8]),
    notes: &mut Vec<Note>,
) {
    let index = usize::from(player).min(AUDIENCES - 1);
    let word =
        |at: usize| message.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    match message.get(1).copied() {
        Some(IN_GAME_CHAT) => {
            if let Ok(text) = messages::decode_text(message) {
                notes.push(Note::Said {
                    player,
                    text: chat_text(text.text),
                    prefix: None,
                    out: false,
                });
            }
        }
        Some(SELECT_CHAT_TYPE) => {
            audiences[index].0 = u8::try_from(word(5).unwrap_or(0).min(3)).expect("a type");
            let (kind, custom) = audiences[index];
            notes.push(Note::Audience { player, kind, custom });
        }
        Some(SELECT_CUSTOM_PLAYER) => {
            let target = word(5).unwrap_or(u32::MAX);
            let flag = message.get(9).is_some_and(|f| *f != 0);
            if target < 32 {
                let bit = 1u32 << target;
                audiences[index].1 =
                    if flag { audiences[index].1 | bit } else { audiences[index].1 & !bit };
            }
            let (kind, custom) = audiences[index];
            notes.push(Note::Audience { player, kind, custom });
        }
        Some(lockstep::original_save::LOAD_OR_SAVE) => {
            // Every peer saves its copy (`EEMLoadOrSaveGame::Execute` 004b876d); a load
            // request only the server loads, and the port's host sends none.
            if let Ok(request) = lockstep::original_save::read(message)
                && lockstep::original_save::part(&request, false, false)
                    == lockstep::original_save::Part::Save
            {
                let name = String::from_utf8_lossy(request.name).into_owned();
                let (autosave, closes_form) = (request.autosave, request.quiet == 0);
                let clock = request.clock;
                notes.push(Note::Save { player, name, autosave, closes_form, clock });
            }
        }
        _ => {}
    }
    assert!(index < AUDIENCES, "a kept player");
}

/// Whether a save request, by the tick it was sent before and its wait id, is one not yet made,
/// `last` being the last one made. A host numbers its wait ids from 1, and so does the next
/// host after it, so the tick tells two apart, and an older one comes late.
fn new_save(last: Option<(u32, u32)>, asked: (u32, u32)) -> bool {
    let new = last.is_none_or(|last| asked.0 > last.0 || asked.0 == last.0 && asked.1 != last.1);
    assert!(new || last.is_some(), "the first is new");
    assert!(last != Some(asked) || !new, "the same is not");
    new
}

/// The wait id of the last save request among a tick's `count` inputs for everyone, which a
/// joiner answers once its copy is saved (`EEPhysics::AnswerPendingQueries` 005478bb answers
/// once with the last).
fn save_requested(count: u8, mut inputs: &[u8]) -> Option<u32> {
    let mut last = None;
    for _ in 0..count {
        let Ok((message, rest)) = lockstep::original_game::next(inputs) else { break };
        inputs = rest;
        if message[2] == lockstep::original_messages::EVERYONE
            && let Ok(request) = lockstep::original_save::read(message)
        {
            last = Some(request.wait_id);
        }
    }
    assert!(inputs.len() <= usize::from(u16::MAX), "a datagram's inputs");
    last
}

/// The host's frame.
impl Playing {
    fn host_frame(
        &mut self,
        now_ms: u64,
        (world, players): (&mut World<'_>, &mut dyn Players),
        said: &[Vec<u8>],
        notes: &mut Vec<Note>,
    ) {
        assert!(said.iter().all(|m| !m.is_empty()), "whole messages");
        let Link::Host { hosted, .. } = &mut self.link else { return };
        let mut pending = self.progress.take_host();
        if !self.told_loaded {
            self.told_loaded = true;
            // The host keeps the civilization purchase's time (`game::civilization_timer`) and
            // answers the civilization requests (`game::civilization_request`).
            world.set_hosting(true);
            self.feed.hosting = true;
            let own = self.feed.own;
            note(&mut self.log, &Made::Hosting);
            seat((&mut self.feed, &mut self.log), (FROM_HOST, own));
            if hosted.server.phase() == Phase::Loading {
                let mut heard = Heard::default();
                hosted.server.set_world_players(world.players_in_use());
                hosted.server.loaded(own, &mut heard);
                pending.push(heard);
            }
        }
        if matches!(hosted.server.phase(), Phase::Running | Phase::Paused) {
            let mut messages: Vec<Vec<u8>> = said.to_vec();
            for message in &mut messages {
                self.orders.stamp(message);
            }
            self.orders.flush(&mut self.limiter, now_ms, MESSAGES_PER_FRAME, &mut |m| {
                messages.push(m.to_vec())
            });
            for message in &messages {
                if let Err(error) = hosted.server.input(message) {
                    eprintln!("the host's own input: {error:?}");
                }
            }
        }
        let (heard, _) = hosted.poll();
        pending.extend(heard);
        for heard in pending {
            self.host_heard(world, players, &heard, notes);
        }
        assert!(self.told_loaded, "loaded");
    }

    /// What the server reported, run: the start's draw, a tick with its checksum, inputs and
    /// physics ticks; a client's pause request toggles the pause; removals are told.
    fn host_heard(
        &mut self,
        world: &mut World<'_>,
        players: &mut dyn Players,
        heard: &Heard,
        notes: &mut Vec<Note>,
    ) {
        let Link::Host { hosted, .. } = &mut self.link else { return };
        if let Some((slot, player)) = heard.loaded {
            seat((&mut self.feed, &mut self.log), (slot, player));
        }
        // A player back with a migrated host plays its seat from its new slot.
        if let Some((_, slot, _)) = heard.joined
            && let Some(player) = hosted.server.player_of(slot)
        {
            seat((&mut self.feed, &mut self.log), (slot, player));
        }
        self.agreed += u32::from(heard.agreed.is_some());
        if heard.start {
            world.draw_game_start();
            note(&mut self.log, &Made::Start);
            self.feed.seat_clients(&hosted.server);
            seats(&self.feed, &mut self.log);
            let seated = hosted.server.seated_players();
            note(&mut self.log, &Made::Absent { seated });
            tell_absent(self.feed.absent_at_start((world, players), seated), notes);
        }
        if heard.pause_request.is_some() {
            match hosted.server.phase() {
                Phase::Running => hosted.server.pause(),
                Phase::Paused => hosted.server.unpause(),
                _ => {}
            }
        }
        if let Some(paused) = heard.paused {
            notes.push(Note::Paused(paused));
        }
        if let Some((mask, resent)) = heard.lag {
            notes.push(Note::Lag { mask, resent });
        }
        if let Some((slot, number, checksum)) = heard.reported {
            note(&mut self.log, &Made::Reported { slot, number, checksum });
        }
        if let Some(vote) = heard.vote {
            note_vote(&mut self.log, vote);
            eprintln!("tick {}: out of sync, slots {:#06x}", vote.number, vote.out_of_sync);
            write_history(&hosted.history, vote.number);
        }
        if let Some(removal) = heard.removed {
            let reason = reason(removal.out_of_sync, removal.booted, removal.exiting);
            // The host's own slot removed ends its game (`EEServer::OnPlayerDropped` 004c34ad).
            if removal.slot == FROM_HOST {
                notes.push(Note::Dropped(reason));
            } else if let Some(player) = self.feed.player_of(removal.slot)
                && hosted.server.seated_players() >> player & 1 == 1
            {
                notes.push(Note::Removed { player, reason });
            }
            // One lost before the seats were told is told of at the start (`tell_absent`).
        }
        // The host's own copy of its save request, handed over as it went out before this
        // tick (`FUN_1004feae`), is saved as every client's is, between the ticks.
        if let Some(request) = heard.save_request {
            self.owed.push(owed::Step::Save(request.message().to_vec()));
        }
        let Some(tick) = heard.tick else { return };
        self.owed.push(owed::Step::Turn(Held {
            number: tick.number,
            rate: tick.rate,
            grant: tick.ticks,
            checksum: tick.checksum,
            dump: tick.dump,
            count: tick.count,
            inputs: tick.inputs().to_vec(),
            removed: Vec::new(),
        }));
        assert!(tick.ticks != server::PRE_GAME, "a game tick");
        assert!(tick.length <= server::TICK_BYTES_MAX, "a tick's inputs");
    }

    /// The host's own run of a tick it sent, or of a physics tick of the last one (`None`): its
    /// checksum goes to the vote, and the messages it has for everyone into its own inputs: the
    /// civilization timer's, and the civilization requests' answers, a refused one as the
    /// host's chat type for everyone (a 0xa1 of 0) and string 0x7c63 as its chat (a 0x7d), so it
    /// is on every chat log.
    fn host_run(
        &mut self,
        (world, players): (&mut World<'_>, &mut dyn Players),
        held: Option<&Held>,
        notes: &mut Vec<Note>,
    ) {
        let Playing {
            link,
            feed,
            orders,
            audiences,
            refusal,
            agreed,
            checksummed,
            unlinked,
            log,
            ..
        } = self;
        let Link::Host { hosted, .. } = link else { return };
        let own = feed.own;
        let input = |server: &mut Server<'_>, message: &[u8]| {
            let mut message = message.to_vec();
            orders.stamp(&mut message);
            if let Err(error) = server.input(&message) {
                eprintln!("the host's message {:#04x}: {error:?}", message[1]);
            }
        };
        let number = held.map_or(0, |held| held.number);
        let counters = feed.counters();
        let mut hear = |world: &World<'_>, event: Event<'_>| match event {
            Event::Dump(counters) => write_dump(world, counters),
            Event::Checksum(value) => {
                hosted.history.summed(sum(world, (number, value), counters));
                note(log, &Made::Summed { number, checksum: value });
                let vote = hosted.server.checksummed(number, value);
                if std::env::var_os("WON_TRACE").is_some() {
                    let inputs = held.map(|held| &held.inputs);
                    let at = world.tick();
                    eprintln!("host CT {number} world {at} sum {value:#010x} {inputs:02x?}");
                }
                *agreed += u32::from(vote.agreed.is_some());
                *checksummed += 1;
                if let Some(vote) = vote.vote {
                    note_vote(log, vote);
                    eprintln!("tick {}: out of sync, slots {:#06x}", vote.number, vote.out_of_sync);
                    write_history(&hosted.history, vote.number);
                }
            }
            Event::Said { player, message } => told_message(audiences, (player, message), notes),
            // Nobody plays from the sender's slot, so this world ran nothing where that peer's
            // own did: the two part here.
            Event::Ran { player: None, message, .. } => {
                let slot = message[3];
                if (1..=server::CLIENT_SLOTS).contains(&slot) && *unlinked & 1 << slot == 0 {
                    *unlinked |= 1 << slot;
                    eprintln!("orders from network slot {slot}, which plays nobody: not run");
                }
            }
            Event::Ran { .. } => {}
            Event::Send(message) => input(&mut hosted.server, message),
            Event::Refused { player, name } => {
                for message in refused(&hosted.server, (player, own), name, refusal) {
                    input(&mut hosted.server, &message);
                }
            }
        };
        match held {
            Some(held) => feed.open(&held.turn(), (world, players), &mut hear),
            None => feed.physics_tick((world, players), &mut hear),
        }
    }
}

/// What the network granted, run at its rate ([`Owed`]).
impl Playing {
    /// This frame's share of what is owed, in order; all of it once the host is lost, since the
    /// election goes on from it (`EEAServerMigration::Execute` 0040529a runs the ticks owed
    /// first). A frame ends with a save, so that the caller writes the world as it then stands.
    fn run_owed(
        &mut self,
        now_ms: u64,
        (world, players): (&mut World<'_>, &mut dyn Players),
        notes: &mut Vec<Note>,
    ) {
        self.owed.wake(now_ms);
        let hosts = self.hosts();
        while !notes.iter().any(Note::ends) {
            let saved = match self.owed.next(self.lost.is_some()) {
                None => return,
                Some(Next::Tick) => {
                    self.run_one((&mut *world, &mut *players), None, notes);
                    false
                }
                Some(Next::Step(owed::Step::Save(request))) => {
                    self.save_between(world, &request, notes);
                    true
                }
                Some(Next::Step(owed::Step::Turn(held))) => {
                    if self.removals(&held.removed, notes) {
                        return;
                    }
                    self.run_one((&mut *world, &mut *players), Some(&held), notes);
                    !hosts && self.save_asked_in(world, &held)
                }
            };
            if saved {
                return;
            }
        }
    }

    /// A turn opened, or one of its physics ticks, into the recording too, if there is one.
    fn run_one(
        &mut self,
        (world, players): (&mut World<'_>, &mut dyn Players),
        held: Option<&Held>,
        notes: &mut Vec<Note>,
    ) {
        let before = world.tick();
        if let Some(held) = held {
            let (rate, count, inputs) = (held.rate, held.count, &held.inputs[..]);
            note(&mut self.log, &Made::Open { rate, count, inputs });
        }
        if self.hosts() {
            self.host_run((&mut *world, &mut *players), held, notes);
        } else {
            self.guest_run((&mut *world, &mut *players), held, notes);
        }
        if let Some(log) = self.log.as_mut().filter(|_| held.is_none()) {
            let sums = log.sums_next();
            log.tick(sums.then(|| players.checksum(world)));
        }
        #[cfg(test)]
        if held.is_none() {
            crate::storm::alike::ticked(world);
        }
        assert!(held.is_none() || world.tick() == before, "a turn opened runs no tick");
        assert!(held.is_some() || world.tick() == before + 1, "a physics tick");
    }

    /// The save request of `request`, which came on its own between two ticks: this copy is
    /// saved now (the caller, from its note), and a joiner answers with its wait id. What the
    /// save changes in the game (`game::saving`) is made here, before another tick.
    fn save_between(&mut self, world: &mut World<'_>, request: &[u8], notes: &mut Vec<Note>) {
        assert!(request.len() > 3, "a request with its sender");
        let Playing { link, feed, audiences, saved, log, .. } = self;
        let Link::Guest { joined, .. } = link else {
            note(log, &Made::SaveAsked { message: request });
            world.game_saved();
            note(log, &Made::Saved);
            let player = feed.player_of(FROM_HOST).unwrap_or(0);
            told_message(audiences, (player, request), notes);
            return;
        };
        let player = feed.player_of(request[3]).unwrap_or(0);
        let Ok(asked) = lockstep::original_save::read(request) else { return };
        // A request sent again because the answer was lost, or one the network repeated, is
        // answered again, not saved again, nor the game changed again: the game may have moved
        // on since, and the host changed its own once.
        if new_save(*saved, (asked.word_10, asked.wait_id)) {
            note(log, &Made::SaveAsked { message: request });
            world.game_saved();
            note(log, &Made::Saved);
            told_message(audiences, (player, request), notes);
            *saved = Some((asked.word_10, asked.wait_id));
        }
        let mut out = Datagrams::default();
        if joined.guest.saved(asked.wait_id, &mut out).is_ok() {
            joined.send(&out);
        }
        assert!(saved.is_some(), "one made, now or before");
    }

    /// A save asked for among a tick's inputs (`EEPhysics::AnswerPendingQueries` 005478bb, right
    /// after the inputs and before the tick's physics ticks): the caller writes it from its
    /// note, and it is answered with its wait id. Whether there was one.
    fn save_asked_in(&mut self, world: &mut World<'_>, held: &Held) -> bool {
        let Link::Guest { joined, .. } = &mut self.link else { return false };
        let Some(wait_id) = save_requested(held.count, &held.inputs) else { return false };
        let tick = world.tick();
        world.game_saved();
        assert_eq!(world.tick(), tick, "a save moves no time");
        note(&mut self.log, &Made::Saved);
        let mut out = Datagrams::default();
        if joined.guest.saved(wait_id, &mut out).is_ok() {
            joined.send(&out);
        }
        assert!(held.count > 0, "an input");
        true
    }

    /// The players a tick removes, told to a joiner's person. Whether the person is one of them,
    /// which ends the game here.
    fn removals(&mut self, removed: &[(u8, bool, bool)], notes: &mut Vec<Note>) -> bool {
        for &(player, out_of_sync, exiting) in removed {
            // The client knows no lag boot from a loss: both say "dropped" and sound Booted.
            let reason = reason(out_of_sync, false, exiting);
            if player == self.feed.own {
                notes.push(Note::Dropped(reason));
                return true;
            }
            if player == FROM_HOST {
                let host = self.feed.player_of(FROM_HOST).unwrap_or(0);
                notes.push(Note::HostRemoved { player: host, out_of_sync });
                // `OnPlayerDropped` (004b02fc) goes on to `HandleConnectionLost` (its vtable's
                // +0x4c, 004b0b74) at once: no silence is waited for.
                let Link::Guest { joined, .. } = &self.link else { continue };
                if !joined.guest.granted() {
                    notes.push(lost_while_loading(self.dissolved.as_deref()));
                    return true;
                }
                if self.lost.is_none() {
                    self.lost = Some(Lost::start());
                }
            } else {
                notes.push(Note::Removed { player, reason });
            }
        }
        assert!(removed.len() <= usize::from(server::WORLD_PLAYERS), "a world's players");
        false
    }
}

/// The messages that tell everyone player `player`'s civilization `name` was refused by the
/// host, world player `own`, in the words of `refusal`.
fn refused(
    server: &Server<'_>,
    (player, own): (u8, u8),
    name: &[u8],
    refusal: &str,
) -> Vec<Vec<u8>> {
    let text = |bytes: Option<&[u8]>| {
        bytes.map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default()
    };
    let (person, host) = (text(server.name_of(player)), text(server.name_of(own)));
    let line = crate::fill_strings(refusal, &[&person, &text(Some(name)), &host]);
    let said = refusal_messages(&line);
    assert!(line.len() >= refusal.len().saturating_sub(6), "the names in their places");
    assert!(said.len() <= 2, "a chat type and a line");
    said
}

/// `step` into the recording under way, if any.
fn note(log: &mut Option<Log>, step: &Made<'_>) {
    if let Some(log) = log {
        log.step(step);
    }
    assert!(!matches!(step, Made::Tick), "a tick is logged with its checksum");
    assert!(!matches!(step, Made::Begin { .. }) || log.is_some(), "begun to record");
}

/// What the host's vote found, into the recording.
fn note_vote(log: &mut Option<Log>, vote: server::Vote) {
    assert!(vote.out_of_sync != 0, "somebody is out");
    assert!(vote.number > 0, "of a tick with a checksum");
    note(log, &Made::OutOfSync { number: vote.number, slots: vote.out_of_sync });
}

/// Network slot `slot` plays world player `player`, recorded when it did not.
fn seat((feed, log): (&mut Feed, &mut Option<Log>), (slot, player): (u8, u8)) {
    if feed.player_of(slot) != Some(player) {
        note(log, &Made::Seat { slot, player });
    }
    feed.seat(slot, player);
    assert_eq!(feed.player_of(slot), Some(player), "seated");
    assert!(player != 0, "nature plays from no slot");
}

/// Every seat as `feed` has them, into the recording.
fn seats(feed: &Feed, log: &mut Option<Log>) {
    for slot in 0..=u8::MAX {
        if let Some(player) = feed.player_of(slot) {
            note(log, &Made::Seat { slot, player });
        }
    }
    assert!(feed.own >= 1, "the person plays a world player");
    // The port's host gives its clients the slots from 1; the original's (004c2536's server) gives
    // its first client slot 0, so only a game hosted here has nobody there.
    assert!(!feed.hosting || feed.player_of(0).is_none(), "nobody plays from slot 0");
}

impl Playing {
    /// Records the game from here on, before its first frame: who plays, and what the network
    /// makes it do ([`Playing::log`]).
    pub fn record(&mut self) {
        assert!(!self.told_loaded && !self.feed.hosting, "from the start");
        let Feed { own, loaded, people, .. } = *self.feed;
        self.log = Some(Log::default());
        note(&mut self.log, &Made::Begin { own, loaded, people });
        seats(&self.feed, &mut self.log);
        assert!(self.log.is_some(), "recorded");
    }

    /// What was recorded and not yet taken, if the game is.
    pub fn log(&mut self) -> Option<&mut Log> {
        assert!(self.feed.own >= 1, "the person plays a world player");
        self.log.as_mut()
    }

    /// The premade civilizations a request is checked against (`dbpremadecivs`).
    pub fn set_premades(&mut self, premades: game::civilization_request::PremadeTable) {
        self.feed.premades = premades;
        assert_eq!(self.feed.premades.len(), premades.len(), "kept");
    }

    /// The line of a refused request (0x7c63): the player's name, the civilization's and the
    /// host's go in its three `%s`.
    pub fn set_refusal(&mut self, line: String) {
        self.refusal = line;
        assert!(self.refusal.len() < 512, "a line of the language file");
        assert!(self.refusal.matches("%s").count() <= 3, "three names");
    }

    /// The person's civilization request (`EECBEditableCivilization::Apply` 006651d9, and the
    /// predefined civilizations' OK, 005d5b00): a 0x7e from their slot for the host alone, sent
    /// with the frame's messages. The host's own goes through its server as a joiner's does.
    pub fn request_civilization(&mut self, codes: &[u16], name: &[u8]) {
        let slots = (self.slot(), self.feed.own);
        let mut out = [0u8; lockstep::original_civilization::ANSWER_BYTES_MAX];
        match lockstep::original_civilization::encode_request(slots, codes, name, &mut out) {
            Ok(length) => self.requests.push(out[..length as usize].to_vec()),
            Err(error) => eprintln!("the civilization request: {error:?}"),
        }
        assert!(self.requests.len() <= 16, "a request a purchase");
        assert!(slots.1 >= 1, "the person's world player");
    }

    /// Whether more than one person plays (`EEMStartLoading::Execute` 004bee57's `+0x2e`).
    pub fn multiplayer(&self) -> bool {
        assert_eq!(self.feed.people & 1, 0, "nobody plays nature");
        self.feed.people.count_ones() > 1
    }
}

/// The host's chat type for everyone, then `line` as its chat; none without a line.
fn refusal_messages(line: &str) -> Vec<Vec<u8>> {
    if line.is_empty() {
        return Vec::new();
    }
    let mut kind = [0u8; 32];
    let mut chat = [0u8; 512];
    let typed = Fields::new(SELECT_CHAT_TYPE, FROM_HOST, &[0])
        .and_then(|f| messages::encode(&f, &mut kind));
    let spoken = Fields::new(IN_GAME_CHAT, FROM_HOST, &[])
        .and_then(|f| messages::encode_text(&f, &[], &chat_bytes(line), &mut chat));
    let mut said = Vec::new();
    if let (Ok(typed), Ok(spoken)) = (typed, spoken) {
        said.push(kind[..typed as usize].to_vec());
        said.push(chat[..spoken as usize].to_vec());
    }
    assert!(said.len() != 1, "both or neither");
    assert!(said.iter().all(|m| m.len() > 4), "whole messages");
    said
}

/// Why a removal happened, in the port's words for it.
fn reason(out_of_sync: bool, booted: bool, exiting: bool) -> Removal {
    let reason = match (out_of_sync, booted, exiting) {
        (true, _, _) => Removal::OutOfSync,
        (false, true, _) => Removal::Lagging,
        (false, false, true) => Removal::Left,
        (false, false, false) => Removal::Lost,
    };
    assert!(!out_of_sync || reason == Removal::OutOfSync, "out of sync first");
    assert!(reason != Removal::Absent, "a removal in a game");
    reason
}

/// A joiner's frame.
impl Playing {
    fn guest_frame(
        &mut self,
        now_ms: u64,
        (world, players): (&mut World<'_>, &mut dyn Players),
        said: &[Vec<u8>],
        notes: &mut Vec<Note>,
    ) {
        let Link::Guest { joined, .. } = &mut self.link else { return };
        let own = self.feed.own;
        if !self.told_loaded {
            self.told_loaded = true;
            let mut out = Datagrams::default();
            joined.guest.loaded(own, &mut out);
            joined.send(&out);
        }
        let (elapsed, _) = joined.elapse();
        if joined.guest.started() && self.lost.is_none() {
            let mut messages: Vec<Vec<u8>> = said.to_vec();
            for message in &mut messages {
                self.orders.stamp(message);
            }
            // While the game is paused what is said still goes, and orders wait: the original
            // sends a message then only when its class says so (`GetCanSendWhilePaused`,
            // lle:10052903; `server::SENT_WHILE_PAUSED` has the chat, its type and audience).
            if !joined.guest.paused() {
                self.orders.flush(&mut self.limiter, now_ms, MESSAGES_PER_FRAME, &mut |m| {
                    messages.push(m.to_vec())
                });
            }
            let most = said.len() + MESSAGES_PER_FRAME as usize;
            assert!(messages.len() <= most, "the orders held to the frame's limit");
            for message in &messages {
                let mut out = Datagrams::default();
                if joined.guest.input(message, &mut out).is_ok() {
                    joined.send(&out);
                }
            }
        }
        let mut heard_any = false;
        for heard in self.progress.take_guest() {
            heard_any = true;
            if self.guest_heard(world, players, &heard, notes) {
                return;
            }
        }
        for _ in 0..DATAGRAMS_PER_FRAME {
            let Link::Guest { joined, .. } = &mut self.link else { return };
            let Some((datagram, _)) = joined.receive() else { break };
            heard_any = true;
            self.silence.heard();
            if self.guest_datagram(world, players, &datagram, notes) {
                return;
            }
        }
        if !heard_any || self.lost.is_some() {
            self.quiet(world, elapsed, notes);
        }
    }

    /// One datagram from the host, run. Whether the game ended for this peer.
    fn guest_datagram(
        &mut self,
        world: &mut World<'_>,
        players: &mut dyn Players,
        datagram: &[u8],
        notes: &mut Vec<Note>,
    ) -> bool {
        let Link::Guest { joined, .. } = &mut self.link else { return true };
        let mut out = Datagrams::default();
        let Ok(heard) = joined.guest.receive(datagram, &mut out) else { return false };
        joined.send(&out);
        self.guest_heard(world, players, &heard, notes)
    }

    /// What one datagram asked, run. Whether the game ended for this peer.
    fn guest_heard(
        &mut self,
        world: &mut World<'_>,
        players: &mut dyn Players,
        heard: &original_guest::Heard<'_>,
        notes: &mut Vec<Note>,
    ) -> bool {
        let Link::Guest { joined, .. } = &mut self.link else { return true };
        if heard.reconnected.is_some() {
            self.lost = None;
        }
        // One datagram can carry a 0x6a for every person, and a migrated host's slot infos:
        // every person plays from the slot the guest's seats now hold (`Heard::player_slot`
        // names only the last 0x6a).
        if heard.player_slot.is_some() || heard.slot_infos > 0 {
            for player in 1..server::WORLD_PLAYERS {
                if let Some(seat) =
                    joined.guest.seat_of(player).filter(|s| s.human && s.slot != 0xff)
                {
                    self::seat((&mut self.feed, &mut self.log), (seat.slot, player));
                }
            }
        }
        if let Some(paused) = heard.paused {
            notes.push(Note::Paused(paused));
        }
        if let Some((mask, resent)) = heard.lag {
            notes.push(Note::Lag { mask, resent });
        }
        if let Some(string) = heard.dropped.and_then(dismissal) {
            notes.push(Note::Dismissed { string });
            return true;
        }
        if heard.start {
            world.draw_game_start();
            note(&mut self.log, &Made::Start);
            if let Link::Guest { joined, .. } = &self.link {
                let sits = |p: &u8| {
                    joined.guest.seat_of(*p).is_some_and(|s| s.human && s.slot != lobby::NO_SLOT)
                };
                let seated =
                    (1..server::WORLD_PLAYERS).filter(sits).fold(0u32, |mask, p| mask | 1 << p);
                note(&mut self.log, &Made::Absent { seated });
                tell_absent(self.feed.absent_at_start((world, players), seated), notes);
            }
        }
        // The host's save request, on its own before the tick that grants nothing.
        if let Some(request) = heard.save_request {
            self.owed.push(owed::Step::Save(request.to_vec()));
        }
        let removed: Vec<_> = heard.removed.iter().collect();
        let Some(tick) = heard.tick else {
            // Before the game no tick is run, and a removal is told at once.
            return self.removals(&removed, notes);
        };
        let waiting = self.owed.turns();
        self.owed.push(owed::Step::Turn(Held {
            number: tick.number,
            rate: tick.rate.max(1),
            grant: tick.ticks,
            checksum: tick.checksum,
            dump: tick.dump,
            count: tick.count,
            inputs: tick.inputs.to_vec(),
            removed,
        }));
        assert_eq!(self.owed.turns(), waiting + 1, "run when its time comes");
        assert!(!self.hosts(), "a joiner's tick");
        false
    }

    /// The joiner's run of a tick the host sent, or of a physics tick of the last one (`None`):
    /// the checksum goes to the host.
    fn guest_run(
        &mut self,
        (world, players): (&mut World<'_>, &mut dyn Players),
        held: Option<&Held>,
        notes: &mut Vec<Note>,
    ) {
        let Playing { link, feed, audiences, checksummed, log, .. } = self;
        let Link::Guest { joined, .. } = link else { return };
        let number = held.map_or(0, |held| held.number);
        let counters = feed.counters();
        let mut hear = |world: &World<'_>, event: Event<'_>| match event {
            Event::Dump(counters) => {
                write_dump(world, counters);
                note(log, &Made::OutOfSync { number, slots: 0 });
                write_history(&joined.history, number);
            }
            Event::Checksum(value) => {
                joined.history.summed(sum(world, (number, value), counters));
                note(log, &Made::Summed { number, checksum: value });
                let mut out = Datagrams::default();
                joined.guest.checksummed(number, value, &mut out);
                if std::env::var_os("WON_TRACE").is_some() {
                    let inputs = held.map(|held| &held.inputs);
                    let at = world.tick();
                    eprintln!("guest CT {number} world {at} sum {value:#010x} {inputs:02x?}");
                }
                joined.send(&out);
                *checksummed += 1;
            }
            Event::Said { player, message } => told_message(audiences, (player, message), notes),
            // Only a host has messages of its own to send.
            Event::Ran { .. } | Event::Send(_) | Event::Refused { .. } => {}
        };
        match held {
            Some(held) => feed.open(&held.turn(), (world, players), &mut hear),
            None => feed.physics_tick((world, players), &mut hear),
        }
    }

    /// No datagram this frame: the silence grows, and a lost host starts the migration
    /// (`notes/neoee_join.md` 7).
    fn quiet(&mut self, world: &mut World<'_>, elapsed: u32, notes: &mut Vec<Note>) {
        let Link::Guest { joined, .. } = &mut self.link else { return };
        if self.lost.is_none() {
            // A tick has arrived by now, the first before the game too (`+0xc0`).
            match self.silence.elapse(elapsed, true) {
                Quiet::Waiting => return,
                Quiet::Lost if !joined.guest.granted() => {
                    notes.push(lost_while_loading(self.dissolved.as_deref()));
                    return;
                }
                Quiet::Warn { left_ms } => {
                    notes.push(Note::HostSilent { left_ms: Some(left_ms) });
                    return;
                }
                Quiet::Lost => {
                    notes.push(Note::HostSilent { left_ms: None });
                    self.lost = Some(Lost::start());
                }
            }
        }
        // The election goes on from the last tick the host sent, once it is run.
        if !self.owed.is_empty() {
            return;
        }
        let Some(lost) = self.lost.as_mut() else { return };
        match lost.elapse(elapsed) {
            Step::Wait => {}
            // The original goes on counting silence over its reconnection, so it loses the peer
            // it chose as it lost the first host (lle:10052d3f, 004b0b74) and elects again, at
            // last itself. So does a player voted out of sync, whom nothing tells: the peer it
            // chooses still plays in the game it was removed from.
            Step::GiveUp => {
                notes.push(Note::HostSilent { left_ms: None });
                *lost = Lost::start();
            }
            Step::Elect => {
                let hosts = |p: &u8| {
                    let seat = joined.guest.seat_of(*p);
                    seat.is_some_and(|s| s.slot == FROM_HOST)
                };
                let lost_host = (1..server::WORLD_PLAYERS).find(hosts).unwrap_or(0);
                let Some(outcome) =
                    joined.guest.elect(&|p| world.player(p).is_none_or(|s| s.defeated))
                else {
                    notes.push(Note::Ended("The host was lost.".to_owned()));
                    return;
                };
                lost.elected(outcome);
                self.feed.migrated(world);
                note(&mut self.log, &Made::Migrated);
                self.orders.migrated();
                match outcome {
                    Outcome::Join { player } => {
                        notes.push(Note::Migrated { host: player, lost: lost_host });
                    }
                    // With nobody to wait for, the server resumes at once, so the person goes on
                    // giving orders, pausing and saving through it.
                    Outcome::Host { reconnects } => {
                        notes.push(Note::Migrated { host: self.feed.own, lost: lost_host });
                        self.lost = None;
                        self.host_migrated(reconnects, notes);
                        world.set_hosting(true);
                        assert!(self.lost.is_none(), "nothing is waited for any more");
                    }
                }
            }
            Step::Connect { player } => {
                let address = joined
                    .guest
                    .address(player)
                    .map(|a| String::from_utf8_lossy(a).trim().to_owned());
                let Some(address) = address.and_then(|a| a.parse::<std::net::IpAddr>().ok()) else {
                    notes.push(Note::Ended(format!("no address for world player {player}")));
                    return;
                };
                joined.redirect(address);
                let mut out = Datagrams::default();
                if joined.guest.reconnect(&mut out).is_some() {
                    joined.send(&out);
                }
            }
        }
    }

    /// This peer was elected to host with `reconnects` others to wait for: a migrated server
    /// on the game port continuing the guest's game counter, with the old host's options and
    /// blocks, as `cargo lan won-join` hosts (`notes/neoee_host.md` 5).
    fn host_migrated(&mut self, reconnects: u8, notes: &mut Vec<Note>) {
        let Link::Guest { joined, .. } = &mut self.link else { return };
        // The guest's options, blocks and addresses are borrowed by the new server for the
        // rest of the game; a spare guest takes its place until the link is the host's.
        let spare = Box::new(Guest::new(original_guest::Config {
            name: b"",
            version: won_join::NEOEE_VERSION,
            content: won_join::NEOEE_CONTENT,
            behind_firewall: false,
            attempts: 1,
            neoee: true,
        }));
        let guest: &'static Guest<'static> =
            Box::leak(core::mem::replace(&mut joined.guest, spare));
        let own = self.feed.own;
        let Some(config) = migrated_config(guest, own) else {
            notes.push(Note::Ended("no game to host on".to_owned()));
            return;
        };
        let seats: [Seat; server::WORLD_PLAYERS as usize] = core::array::from_fn(|player| {
            let player = u8::try_from(player).expect("sixteen");
            let none = Seat { human: false, slot: 0xff, firewalled: false, out: false };
            guest.seat_of(player).unwrap_or(none)
        });
        let counted = guest.counted().max(1);
        let server = Server::migrated(config, seats, own, counted, reconnects);
        // Nobody joins a game played on alone, so any port serves it.
        let port = if reconnects == 0 { 0 } else { joined.game_port };
        match Hosted::open(Box::new(server), port) {
            Ok(hosted) => {
                self.link = Link::Host { hosted: Box::new(hosted), lobby: None };
                self.feed.keep_only_host(own);
                self.feed.hosting = true;
                note(&mut self.log, &Made::KeepOnlyHost { own });
                note(&mut self.log, &Made::Hosting);
                self.told_loaded = true;
                assert_eq!(self.feed.player_of(FROM_HOST), Some(own), "the host's own seat");
            }
            Err(e) => notes.push(Note::Ended(format!("could not host the game on: {e}"))),
        }
        assert!(own >= 1, "a world player to host as");
    }

    /// Leaving: a joiner sends 0x24 so the host removes it at once; a host tells everyone with
    /// its last tick ([`Server::host_leaves`]), so the others take the game over at once, and
    /// stays for their answers ([`Playing::farewell`]).
    pub fn leave(&mut self) {
        if self.leaving.is_some() {
            return;
        }
        self.start_leaving();
        let start = std::time::Instant::now();
        for _ in 0..HOST_LEAVES_MS {
            let waited = u32::try_from(start.elapsed().as_millis()).unwrap_or(u32::MAX);
            if self.farewell(waited) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(self.over, "left");
    }

    /// The word that this peer goes.
    fn start_leaving(&mut self) {
        if let Link::Host { hosted, .. } = &mut self.link {
            hosted.server.host_leaves(&mut Heard::default());
        }
        if let Link::Guest { joined, .. } = &mut self.link
            && joined.guest.seat().is_some()
        {
            let mut out = Datagrams::default();
            joined.guest.leave(&mut out);
            joined.send(&out);
        }
        (self.over, self.leaving) = (true, Some(0));
        assert!(self.over, "leaving");
    }

    /// A look at the network `waited` milliseconds after leaving: whether this peer can go. A
    /// host can once everyone has answered its last tick, and after [`HOST_LEAVES_MS`] anyway;
    /// until then it repeats that tick every [`FAREWELL_PERIOD_MS`] to whoever lacks it.
    fn farewell(&mut self, waited: u32) -> bool {
        let Link::Host { hosted, .. } = &mut self.link else { return true };
        let repeats = self.leaving.as_mut().expect("leaving");
        hosted.poll();
        if hosted.server.told_gone() || waited > HOST_LEAVES_MS {
            return true;
        }
        if waited > (*repeats + 1) * FAREWELL_PERIOD_MS {
            hosted.repeat_farewell();
            *repeats += 1;
        }
        assert!(*repeats <= HOST_LEAVES_MS / FAREWELL_PERIOD_MS, "bounded");
        false
    }
}

/// The pause (`notes/interface.md` 9.3): the host's server pauses and unpauses
/// (`NESynchronousServer::PauseGame` and `UnpauseGame`, sent to everyone and waited for);
/// a joiner can only ask.
impl Playing {
    /// Whether this peer runs the game's server, which the original's pause needs (the
    /// communications object's slot 4, true only on `NESynchronousServer`).
    pub fn hosts(&self) -> bool {
        matches!(self.link, Link::Host { .. })
    }

    /// Whether the game stands paused for this peer: the communications object's `+0x2d`
    /// (`SetIsGamePaused`), set on a joiner by the host's 0x33 and on the host as its server
    /// enters the paused state.
    pub fn paused(&self) -> bool {
        let paused = match &self.link {
            Link::Host { hosted, .. } => hosted.server.phase() == Phase::Paused,
            Link::Guest { joined, .. } => joined.guest.paused(),
        };
        assert!(!paused || self.told_loaded, "paused only once the game is under way");
        paused
    }

    /// The host pauses (`pausing`) or unpauses its running game; anything already under way
    /// is left as it is, as the server leaves it. A joiner does nothing.
    pub fn set_paused(&mut self, pausing: bool) {
        let Link::Host { hosted, .. } = &mut self.link else { return };
        if pausing {
            hosted.server.pause();
        } else {
            hosted.server.unpause();
        }
        assert!(matches!(self.link, Link::Host { .. }), "the host's");
    }

    /// The host asks every peer to save the game as `name` (`lockstep::original_save`): the
    /// request goes on its own before the next tick, from the host's slot, numbered by the
    /// saves asked so far, and the host saves its own copy as it goes out; that tick grants no
    /// physics tick, nor does any until every client has answered (`Server::save`). A joiner
    /// does nothing.
    /// Whether the request went in.
    pub fn request_save(&mut self, name: &str, asked: Asked) -> bool {
        let Link::Host { hosted, .. } = &mut self.link else { return false };
        self.saves_asked += 1;
        // `+0x1d` is 1 for an automatic save (`AutoSaveGame_00545b79`, the constructor's call
        // at 00545c14) and a quick save (00649d51), and 0 for the save screen's (005d6215),
        // which the server's form closes on; `+0x18` is this machine's clock (`TMGetTime`,
        // 005d60cd, 00545c07, 00649d51), which every peer's copy keeps in its header.
        let request = lockstep::original_save::Request {
            from_slot: FROM_HOST,
            load: false,
            quiet: u8::from(asked != Asked::Screen),
            clock: crate::machine_clock(),
            wait_id: self.saves_asked,
            autosave: asked == Asked::Automatic,
            word_10: 0,
            name: name.as_bytes(),
        };
        let mut message = [0u8; 512];
        let Ok(size) = lockstep::original_save::write(&request, &mut message) else { return false };
        let sent = hosted.server.save(&message[..size as usize], self.saves_asked);
        assert!(self.saves_asked > 0, "counted");
        sent
    }

    /// A joiner asks the host to pause or go on (0x39, `Guest::request_pause`); the host's
    /// answer comes as its 0x33 or 0x35. Whether it was sent.
    pub fn request_pause(&mut self) -> bool {
        let Link::Guest { joined, .. } = &mut self.link else { return false };
        let mut out = Datagrams::default();
        let sent = joined.guest.request_pause(&mut out);
        joined.send(&out);
        assert!(sent || out.count == 0, "nothing unsent");
        sent
    }
}

/// The migrated server's configuration: the old host's options and blocks, this peer's
/// address, numbered on from the guest's game counter.
fn migrated_config(guest: &'static Guest<'static>, own: u8) -> Option<Config<'static>> {
    let options = guest.options()?;
    let closed = PlayerInformation { kind: lobby::BLOCK_CLOSED, last: 1, ..BLOCK_DEFAULT };
    let blocks: [PlayerInformation<'static>; 16] = core::array::from_fn(|index| {
        guest.block(u8::try_from(index).expect("sixteen")).unwrap_or(closed)
    });
    let config = Config {
        options,
        blocks,
        seed: 0,
        host_address: guest.address(own).unwrap_or(b""),
        version: won_join::NEOEE_VERSION,
        content: won_join::NEOEE_CONTENT,
        rate: 20,
        grant: 7,
        interval_ms: server::SEND_INTERVAL_MS,
        first_number: guest.counted().max(1),
    };
    assert!(own >= 1, "a world player of its own");
    assert!(config.first_number >= 1, "numbered on");
    Some(config)
}

/// What a joiner whose host is lost before it granted a physics tick is told, the game started
/// (0x2d) or not: there is no game to take over yet (`HandleConnectionLost` 004b0b74 with `+0xbc`,
/// the ticks granted, 0, then `EEUserInterface::CancelGame`
/// 0065fb7c). A game that came from the lobby is told of in the lobby's own words, `dissolved`, as
/// the lobby shows again (0067e7d2, 0067e6dd), and one without a lobby in string 0x271b.
fn lost_while_loading(dissolved: Option<&str>) -> Note {
    let note = match dissolved {
        Some(words) => Note::Dissolved(words.to_owned()),
        None => Note::Dismissed { string: crate::host_lines::HOST_GONE },
    };
    assert!(note.ends(), "no game follows");
    assert!(dissolved.is_none_or(|words| !words.is_empty()), "the lobby has words for it");
    note
}

/// The string of a 0x23 that ends a seated client's stay (`lockstep::original_kick::answer`): a
/// removal's or the host gone's; none for the silent one (0), and nothing at all for a result
/// the original ignores.
pub(super) fn dismissal(result: i32) -> Option<u32> {
    use lockstep::original_kick::{Answer, answer};
    let string = match answer(result, true) {
        Answer::Shown { string, .. } => Some(string),
        Answer::Silent => Some(0),
        Answer::Admitted | Answer::Ignored => None,
    };
    assert!(string != Some(0) || result == lockstep::original_kick::BOOTED, "silent");
    string
}

/// The longest a leaving host stays for the others' acknowledgements of its last tick.
const HOST_LEAVES_MS: u32 = 3_000;
/// How often it repeats that tick to whoever lacks it meanwhile. The lag rule's own first
/// repeat comes after a second: one lost datagram then cost a player the game, who either ran
/// the last tick without its orders or waited out the host's silence (25 s) while the new host
/// waited 20.
const FAREWELL_PERIOD_MS: u32 = 100;

/// A block's fields before the old host's 0x5b set them.
const BLOCK_DEFAULT: PlayerInformation<'static> = PlayerInformation {
    index: 0,
    kind: lobby::BLOCK_OPEN,
    saved_kind: lobby::BLOCK_OPEN,
    name: b"",
    unread: 0,
    colour: 0,
    team: 0,
    citizens: 0,
    ready: 0,
    local: 0,
    last: 1,
};

/// Tells of each player of `absent` (a bit each), lost while the others loaded: "dropped out
/// of the game" (0x7794), whatever took it.
fn tell_absent(absent: u32, notes: &mut Vec<Note>) {
    let before = notes.len();
    for player in (1..server::WORLD_PLAYERS).filter(|p| absent >> p & 1 == 1) {
        notes.push(Note::Removed { player, reason: reason(false, false, false) });
    }
    assert_eq!(notes.len() - before, absent.count_ones() as usize, "a line each");
    assert!(absent & 1 == 0, "nature never leaves");
}

/// A test's network: seeded trouble and a told clock (`lan::weather`).
#[cfg(test)]
impl Playing {
    fn weather(&mut self) -> &mut Option<lan::weather::Weather> {
        match &mut self.link {
            Link::Host { hosted, .. } => &mut hosted.weather,
            Link::Guest { joined, .. } => &mut joined.weather,
        }
    }

    /// Whether a guest has heard the game start, and a physics tick granted.
    pub fn guest_began(&self) -> (bool, bool) {
        let Link::Guest { joined, .. } = &self.link else { return (false, false) };
        let began = (joined.guest.started(), joined.guest.granted());
        assert!(began.0 || !began.1, "started before a tick is granted");
        assert!(!self.hosts(), "a joiner");
        began
    }

    /// A guest hears a tick remove its host: what the person is told, whether the game ends here,
    /// and whether a new host is to be elected.
    pub fn host_removed(&mut self) -> (Vec<Note>, bool, bool) {
        assert!(!self.hosts(), "a joiner");
        let mut notes = Vec::new();
        let over = self.removals(&[(FROM_HOST, false, true)], &mut notes);
        assert!(!notes.is_empty(), "told");
        (notes, over, self.lost.is_some())
    }

    /// The address of this machine a guest hears its host on, for a game on one machine: the
    /// host's address and the guest's port.
    pub fn guest_address(&self) -> Option<std::net::SocketAddr> {
        let Link::Guest { joined, .. } = &self.link else { return None };
        let address = std::net::SocketAddr::new(joined.host, joined.port());
        assert!(address.port() != 0, "a bound socket");
        assert!(!address.ip().is_unspecified(), "a machine's address");
        Some(address)
    }

    pub fn set_weather(&mut self, weather: Option<lan::weather::Weather>) {
        *self.weather() = weather;
    }

    /// `elapsed_ms` pass before the next frame, with the cable out when `cut`.
    pub fn pass(&mut self, elapsed_ms: u32, cut: bool) {
        // A guest elected host has a new socket, in clear weather from then on.
        let weather = self.weather().get_or_insert_with(|| lan::weather::Weather::new(1));
        weather.elapsed_ms += elapsed_ms;
        weather.cut = cut;
    }

    /// Starts leaving, for the test to step with [`Playing::leave_step`] while the others play.
    pub fn leave_stepped(&mut self) {
        self.start_leaving();
        assert!(self.over, "leaving");
    }

    /// `elapsed_ms` pass for a peer that left `waited` milliseconds ago: whether it is gone.
    pub fn leave_step(&mut self, elapsed_ms: u32, waited: u32) -> bool {
        self.pass(elapsed_ms, false);
        self.farewell(waited)
    }
}

#[cfg(test)]
mod tests;
