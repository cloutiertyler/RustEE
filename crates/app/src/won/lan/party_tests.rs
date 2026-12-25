//! A LAN party in one process: two to eight people meet in the app's own LAN room, start, build
//! the game as the app builds it and play it through the app's own network peers over loopback,
//! with computer players, orders from everyone, and a seeded bad network (`lan::weather`) on a
//! clock the test tells, so a long game plays as fast as the worlds run. Every world's original
//! checksum is compared at every tick they share.
//!
//! `EE_PARTY_TICKS` plays longer games than the suite does (72,000 ticks are an hour).
//! `EE_PARTY_SEED` and `EE_PARTY_GAME` set the orders' seed and the host's, which every game
//! prints (a test of several games takes the host's seeds in order, with commas between, and
//! without `EE_PARTY_SEED` gives each its own orders), and `EE_PARTY_DIGESTS=1` keeps whole
//! states from the start, to name the first tick
//! whose parts differ; `EE_PARTY_LOST`, `EE_PARTY_REPEATED` and `EE_PARTY_LATE` give any of these games a bad
//! network, in percent.

mod chooser;
mod hunt;
mod leaving;
mod loading;
mod person;
mod recorded;
mod resume;
mod saves;

use super::tests::here;
use super::*;
use crate::won::game::Build;
use crate::won::peer::{Asked, Note, Peer};
use game::command::Action;
use game::digest::Digest;
use game::parity::OriginalCounters;
use game::world::World;
use lan::weather::Weather;
use std::collections::{BTreeMap, BTreeSet};

/// The screen the rooms are drawn at.
const SIZE: (u32, u32) = (800, 600);
/// A frame of the told clock.
const FRAME_MS: u32 = 25;

/// The frames without a tick after which the test waits for the machine: over a send period.
const STILL_FRAMES: u32 = 20;

/// How often whole states are compared, in ticks: 20 grants of 7.
const WHOLE_TICKS: u32 = 140;

/// What the room is set to before Start.
#[derive(Clone, Default)]
pub(crate) struct Table {
    pub people: usize,
    pub computers: usize,
    /// The room's options to set, by number, with the list entry (or 0 and 1 for a box).
    pub options: Vec<(u8, i32)>,
    pub scenario: Option<std::path::PathBuf>,
    /// A save of the port's the host chooses instead, and everyone's names when they are not
    /// P0, P1 and so on.
    pub save: Option<std::path::PathBuf>,
    pub names: Vec<String>,
    /// The joiners' worlds are built while the host still tells the others to load.
    pub quick: bool,
    /// Every joiner is numbered as an original host numbers its clients, the first in slot 0
    /// (`lan::numbering`).
    pub from_zero: bool,
    /// The joiners, by place at the table, who write from any port, as NeoEE does, so that the
    /// host marks them as unable to host (`lan::guest_port`).
    pub strangers: Vec<usize>,
    /// The people, by place at the table, who tick their row's observe box before Ready.
    pub observers: Vec<usize>,
}

impl Table {
    fn name(&self, at: usize) -> String {
        self.names.get(at).cloned().unwrap_or_else(|| format!("P{at}"))
    }
}

fn frames(sessions: &mut [LanSession], count: u32, until: &dyn Fn(&[LanSession]) -> bool) {
    frames_numbered(sessions, count, (false, &[]), until);
}

/// [`frames`], each joiner numbered from 0 when `from_zero`, and `strangers` writing from any
/// port.
fn frames_numbered(
    sessions: &mut [LanSession],
    count: u32,
    (from_zero, strangers): (bool, &[usize]),
    until: &dyn Fn(&[LanSession]) -> bool,
) {
    for _ in 0..count {
        for at in 0..sessions.len() {
            sessions[at].frame(&[], SIZE);
            if let (true, Network::Connecting(connecting)) = (from_zero, &mut sessions[at].network)
            {
                connecting.count_from_zero();
            }
            if let (true, Network::Connecting(connecting)) =
                (strangers.contains(&at), &mut sessions[at].network)
            {
                connecting.write_from_any_port();
            }
            let mut all: Vec<&mut LanSession> = sessions.iter_mut().collect();
            tests::share_game_port(&mut all);
        }
        if until(sessions) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// How many joiners the host's room counts ready.
fn ready(session: &LanSession) -> usize {
    let Network::Hosting(lobby) = &session.network else { return 0 };
    let is_ready = |id: &u16| lobby.host.client(*id).is_some_and(|c| c.1.is_some_and(|r| r.ready));
    lobby.host.client_ids().filter(|&id| id != 1).filter(is_ready).count()
}

/// The host sets its room as `table` says: the scenario, the computer players, the options.
fn set_room(host: &mut LanSession, table: &Table) {
    if let Some(path) = &table.scenario {
        host.choose_file(path, true);
    }
    if let Some(path) = &table.save {
        host.choose_file(path, false);
        assert!(host.chosen.is_some(), "{:?}", host.chat);
    }
    for row in table.people..table.people + table.computers {
        let kind = host.panel.rows[row][usize::from(room::STATE)].expect("the row's type");
        host.build.tree.node_mut(kind).props.selected = i32::from(room::COMPUTER);
        host.room_action(&Action_::Selected { combo: kind, entry: i32::from(room::COMPUTER) });
    }
    for (option, value) in &table.options {
        let id = host.panel.options[usize::from(*option)].expect("the option's control");
        let props = &mut host.build.tree.node_mut(id).props;
        (props.selected, props.checked) = (*value, *value != 0);
        host.room_action(&Action_::Selected { combo: id, entry: *value });
    }
}

/// The person at `session` ticks the observe box of their own row (`room::OBSERVER`).
fn observe(session: &mut LanSession) {
    let row = session.room_state().and_then(room::Room::own).expect("seated");
    let controls = session.panel.rows[usize::from(row)];
    let id = controls[usize::from(room::OBSERVER)].expect("the row's observe box");
    session.build.tree.node_mut(id).props.checked = true;
    session.room_action(&Action_::Toggled { id, checked: true });
    assert!(session.build.tree.node(id).props.checked, "ticked");
}

/// The people of `table` meet in a room, the host sets it, everyone says Ready and the host
/// starts. Each one's game to build, the host's first; none without the lobby's scripts.
pub(crate) fn meet(table: &Table) -> Option<Vec<Started>> {
    meet_hearing(table).map(|(started, _)| started)
}

/// [`meet`], with the lines the host's room showed.
fn meet_hearing(table: &Table) -> Option<(Vec<Started>, Vec<String>)> {
    let mut host = LanSession::open_on(&here(), (&table.name(0), SIZE), lan::Ports::ANY).ok()?;
    (host.game_port, host.transfer_port) = (0, 0);
    host.host();
    assert!(matches!(host.network, Network::Hosting(_)), "hosting: {:?}", host.chat);
    let ports = host.ports;
    let mut all = vec![host];
    // Each party its own folders: `cargo test` plays several in one process at once, and two
    // joiners downloading into one folder read each other's half-written saves.
    static PARTIES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let party = PARTIES.fetch_add(1, Ordering::Relaxed);
    for at in 1..table.people {
        let mut joiner =
            LanSession::open_on(&here(), (&table.name(at), SIZE), ports).expect("scripts");
        joiner.game_port = 0;
        let folder = format!("party-{}-{party}-{at}", std::process::id());
        joiner.downloads = std::env::temp_dir().join(folder);
        all.push(joiner);
        frames(&mut all, 2000, &|s| !s[at].listed.is_empty());
        let games = all[at].parts.games.expect("the game list");
        all[at].build.tree.node_mut(games).props.selected = 0;
        all[at].join();
        frames(&mut all, 2000, &|s| tests::seated(&s[at]));
        assert!(tests::seated(&all[at]), "seated: {:?}", all[at].chat);
    }
    set_room(&mut all[0], table);
    for &at in &table.observers {
        observe(&mut all[at]);
    }
    let guests = table.people - 1;
    let here_already = |s: &LanSession| s.room_state().is_some_and(|r| r.may_be_ready());
    frames(&mut all, 4000, &|s| s[1..].iter().all(here_already));
    for joiner in &mut all[1..] {
        joiner.start_or_ready();
    }
    frames(&mut all, 4000, &|s| ready(&s[0]) == guests);
    assert_eq!(ready(&all[0]), guests, "ready: {:?}", all[0].chat);
    // What the host chose, or left as the room opened, is what every guest is shown.
    for option in 0..room::OPTIONS {
        let shown = |s: &LanSession| s.room_state().map(|r| r.option(option));
        let values: Vec<_> = all.iter().map(shown).collect();
        assert!(values.iter().all(|v| *v == values[0]), "option {option}: {values:?}");
    }
    all[0].start_or_ready();
    if table.quick {
        frames(&mut all, 8000, &|s| s[1..].iter().all(|s| s.started.is_some()));
        assert!(all[0].started.is_none(), "the host is still at it");
        for joiner in &mut all[1..] {
            let started = joiner.started.as_mut().expect("loading");
            let crate::won::game::Link::Guest { joined, .. } = &mut started.link else {
                panic!("a joiner")
            };
            let mut out = lockstep::original_guest::Outbox::default();
            joined.guest.loaded(started.own, &mut out);
            joined.send(&out);
        }
    }
    let all_started = |s: &[LanSession]| s.iter().all(|s| s.started.is_some());
    let kinds = (table.from_zero, &table.strangers[..]);
    frames_numbered(&mut all, 8000, kinds, &all_started);
    let started: Vec<Option<Started>> = all.iter_mut().map(LanSession::take_started).collect();
    assert!(started.iter().all(Option::is_some), "started: {:?}", all[0].chat);
    let started: Vec<Started> = started.into_iter().flatten().collect();
    let people = u32::try_from(table.people).unwrap();
    assert!(started.iter().all(|s| s.people.count_ones() == people), "everyone counted");
    Some((started, all[0].chat.clone()))
}

use super::super::input::Action as Action_;

/// One machine's sources, as `play_lan` and `play` make them from the game started.
pub(super) struct Machine {
    pub options: crate::Options,
    pub sim: crate::sim::Sim,
    pub data: Option<crate::sim::ComputerData>,
    pub script: Option<crate::triggers::Script>,
}

impl Machine {
    /// The options `play_lan` starts the game with.
    fn options(started: &Started) -> crate::Options {
        let mut options = crate::parse(&started.arguments()).unwrap();
        options.won = Some(started.scenario_start().unwrap().0);
        options.people = Some(started.people);
        assert!(started.people & 1 << options.player != 0, "its own person plays");
        assert!(!options.watches(), "a game played");
        options
    }

    pub fn of(started: &Started) -> Machine {
        let options = Machine::options(started);
        let (_, _, (sim, data, _)) = crate::load_sources(&here(), &options).unwrap();
        let (script, _) = crate::scenario_script(&here(), &options, true).unwrap();
        Machine { options, sim: sim.expect("a game"), data, script }
    }
}

/// What [`Happening::SayPaused`] says.
const PAUSED_LINE: &str = "said while paused";

/// What befalls the party, at a tick of the host's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Happening {
    /// The peer asks for a pause (the host pauses); it ends 2 s later.
    Pause(usize),
    /// The person says [`PAUSED_LINE`] once their game is paused.
    SayPaused(usize),
    /// The person chooses a chat type (`original_chat`), with the second peer's person the one
    /// custom recipient, then says "type" and its number.
    SayTo(usize, u8, usize),
    /// Two people make peace.
    Peace(usize, usize),
    /// The first person alone offers the second peace.
    Offer(usize, usize),
    /// The first person gives the second this much food.
    Give(usize, usize, u32),
    /// The peer leaves from its menu.
    Leave(usize),
    /// A joiner leaves from its menu and its one word of it is lost.
    LeaveUnheard(usize),
    /// The person gives up, and watches on.
    Resign(usize),
    /// The person's first building that can trains a citizen.
    Train(usize),
    /// A Clubman nobody else has stands in the joiner's world: it is out of sync.
    Stray(usize),
    /// The peer's cable comes out.
    Cut(usize),
    /// The peer's cable comes out for this many milliseconds, fewer than its silence lasts.
    Unplug(usize, u64),
    /// The same for longer: when it is back in, its game is its own.
    Lose(usize, u64),
    /// The peer's machine stands still this many milliseconds: it reads nothing and sends
    /// nothing, and what comes waits at its socket.
    Stall(usize, u64),
    /// The host asks everyone to save, by the save screen or the automatic save.
    Save,
    AutoSave,
    /// The peer presses Save on its save screen, or its quick save key (`saves::press`).
    PressSave(usize),
    QuickSave(usize),
}

/// What people are still to say or offer.
#[derive(Default)]
struct Planned {
    saying: Option<usize>,
    telling: Option<(usize, u8, u32)>,
    /// What people do in the diplomacy window, one a frame each.
    acts: Vec<(usize, Action)>,
    /// The peers whose cable comes back in, and when.
    back: Vec<(usize, u64)>,
    /// The peers whose game is their own though their cable is in, a bit each.
    linked: u32,
}

impl Planned {
    /// Whether peer `at` plays a game of its own with its cable in ([`Happening::Stray`]).
    fn linked(&self, at: usize) -> bool {
        assert!(at < 32, "a bit each");
        self.linked & 1 << at != 0
    }

    /// Whether peer `at`'s cable is out at `now`, `cut` when its game is not the others'.
    fn unplugged(&self, at: usize, cut: bool, now: u64) -> bool {
        assert!(self.back.len() < 32, "a few times");
        let back = self.back.iter().rev().find(|(who, _)| *who == at);
        back.map_or(cut && !self.linked(at), |(_, back)| now < *back)
    }

    /// Takes up `happening`, at `frame`; one that is not of these changes nothing.
    fn plan(
        &mut self,
        happening: Happening,
        (peers, people): (&mut [Option<Peer>], &[u8]),
        (frame, cut): (u32, &mut [bool]),
    ) {
        assert_eq!(peers.len(), people.len(), "a person a peer");
        match happening {
            Happening::SayPaused(at) => self.saying = Some(at),
            Happening::SayTo(at, kind, to) => {
                peers[at].as_mut().expect("here").choose_audience(kind, 1 << people[to]);
                self.telling = Some((at, kind, frame));
            }
            Happening::Peace(one, other) => {
                assert_ne!(one, other, "two people");
                let peace = |other: usize| Action::SetStance { other: people[other], war: false };
                self.acts.extend([(one, peace(other)), (other, peace(one))]);
            }
            Happening::Offer(one, other) => {
                self.acts.push((one, Action::SetStance { other: people[other], war: false }));
            }
            Happening::Give(from, to, amount) => {
                self.acts.push((from, Action::Tribute { to: people[to], resource: 2, amount }));
            }
            Happening::Unplug(at, milliseconds) | Happening::Lose(at, milliseconds) => {
                cut[at] |= matches!(happening, Happening::Lose(..));
                self.back.push((at, u64::from(frame) * u64::from(FRAME_MS) + milliseconds));
            }
            _ => {}
        }
    }

    /// What the person at `at` does in `frame`: an offer of peace, and what they say, a greeting
    /// too when `hello`. A line is said in the frame its chat type is chosen in.
    fn due(
        &mut self,
        (at, frame): (usize, u32),
        paused: bool,
        hello: bool,
    ) -> (Option<Action>, Vec<String>) {
        let mut lines = Vec::new();
        lines.extend(hello.then(|| format!("hello from {at}")));
        let says = self.saying.take_if(|who| *who == at && paused);
        lines.extend(says.map(|_| PAUSED_LINE.to_string()));
        let tells = self.telling.take_if(|(who, _, since)| *who == at && *since <= frame);
        lines.extend(tells.map(|(_, kind, _)| format!("type {kind}")));
        let turn = self.acts.iter().position(|(who, _)| *who == at);
        assert!(lines.len() <= 3, "a line of each");
        (turn.map(|index| self.acts.remove(index).1), lines)
    }
}

/// The network's trouble, in percent.
#[derive(Clone, Copy, Debug, Default)]
struct Trouble {
    lost: u32,
    repeated: u32,
    late: u32,
    /// The tick from which nobody orders or says anything.
    quiet: Option<u32>,
    /// At an automatic save the game goes on from the save itself, with the draw every game
    /// starts with, as a game resumed from it does: the two are then one game.
    from_save: bool,
    /// Every peer's app watches its own clock for an automatic save, by its own options, and
    /// the last peer's disk refuses every save (`saves`).
    own_saves: bool,
    /// Everyone starts with ten of the fastest units there are, beside a unit of theirs.
    flying: bool,
    /// Eight clubmen of everyone's, people's and computers', stand at every computer's town.
    clash: bool,
    /// Another game on the host's machine writes its ticks to every guest's port.
    neighbour: bool,
    /// Every peer records its game, and each recording is watched at the end (`recorded`).
    recorded: bool,
}

/// The furthest tick of `worlds`.
fn reached_by(worlds: &[Box<World<'_>>]) -> u32 {
    assert!(!worlds.is_empty(), "a game");
    worlds.iter().map(|w| w.tick()).max().unwrap_or(0)
}

/// A tick of another game, far ahead of this one, to `address`, as that game's host seals it.
fn neighbours_tick(socket: &std::net::UdpSocket, address: SocketAddr) {
    let mut tick = [0, 0x26, 0xff, 0xfe, 0x88, 0x13, 0, 0, 7, 20, 0, 0, 0];
    lockstep::original::seal(&lockstep::original::key_table(), 1, &mut tick);
    assert!(address.port() != 0, "a guest's socket");
    let sent = socket.send_to(&tick, address).expect("sent");
    assert_eq!(sent, tick.len(), "whole");
}

/// Ten units, five of each of the two fastest classes, for each of `people`.
fn give_the_fastest(world: &mut World<'_>, people: &[u8]) {
    assert!(!people.is_empty() && !people.contains(&0), "people, not nature");
    for &player in people {
        let speed = |class: u16| world.kind(player, class).maximum_velocity;
        let mut classes: Vec<u16> =
            (0..u16::MAX).take_while(|&c| world.class(c).is_some()).collect();
        classes.sort_by(|a, b| speed(*b).total_cmp(&speed(*a)));
        let home = world.units().iter().find(|u| u.alive && u.owner == player).expect("a unit");
        let (x, y) = (home.x, home.y);
        let mut made = 0;
        for class in classes {
            let fifth = (0..5).filter(|_| world.spawn(player, class, x, y, None).is_ok()).count();
            made += usize::from(fifth == 5);
            if made == 2 {
                break;
            }
        }
        assert_eq!(made, 2, "two classes player {player} may have");
    }
}

/// The class of a Clubman, by its place in `dbobjects`.
const CLUBMAN: u16 = 20;

/// Eight clubmen of every player's beside a unit of each player not among `people`.
fn set_fighting(world: &mut World<'_>, people: &[u8]) {
    assert!(!people.is_empty() && !people.contains(&0), "people, not nature");
    let computers: Vec<u8> = (1..world.player_count()).filter(|p| !people.contains(p)).collect();
    assert!(!computers.is_empty(), "someone to fight");
    for computer in computers {
        let home = world.units().iter().find(|u| u.alive && u.owner == computer).expect("a unit");
        let (x, y) = (home.x, home.y);
        for &player in people.iter().chain(&[computer]) {
            let made = (0..8).filter(|_| world.spawn(player, CLUBMAN, x, y, None).is_ok()).count();
            assert_eq!(made, 8, "player {player}'s clubmen");
        }
    }
}

/// A draw (splitmix64).
pub(super) fn draw(state: &mut u64, bound: usize) -> usize {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut mixed = *state;
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    usize::try_from(mixed % bound as u64).unwrap()
}

/// An order player `player` might give its units: a walk, an attack on anybody's unit, work on
/// any object, a stop, a tribute or a change of diplomacy.
pub(crate) fn order(world: &World<'_>, player: u8, state: &mut u64) -> Option<Action> {
    let own: Vec<u32> =
        world.units().iter().filter(|u| u.alive && u.owner == player).map(|u| u.id).collect();
    let unit = *own.get(draw(state, own.len().max(1)))?;
    let units = world.units();
    assert!(units.len() >= own.len(), "among them its own");
    let other = units[draw(state, units.len())];
    let side = world.map().side() as usize;
    let mut tile = || u16::try_from(draw(state, side)).unwrap();
    let goal = (tile(), tile());
    Some(match draw(state, 8) {
        0..=2 => Action::Move { unit, goal },
        3 if other.alive && other.owner != player => Action::Attack { unit, target: other.id },
        4 if other.alive => Action::Gather { unit, target: other.id },
        5 => Action::Stop { unit },
        6 => Action::Tribute {
            to: u8::try_from(1 + draw(state, 8)).unwrap(),
            resource: 2,
            amount: 10,
        },
        _ => Action::SetBehavior { unit, stance: u8::try_from(draw(state, 3)).unwrap() },
    })
}

/// What a played party left behind.
struct Played {
    /// Each peer's notes, and the last tick of its world.
    notes: Vec<Vec<Note>>,
    ticks: Vec<u32>,
    /// The peers still in the game at the end.
    playing: Vec<usize>,
    /// The worlds compared at ticks two or more of them reached.
    compared: u32,
    /// Every tick's checksum, and the whole state's digest now and then.
    seen: BTreeMap<u32, (u32, Option<Digest>)>,
    /// The saves each peer wrote, and the players out of the game at the end, a bit each.
    saves: Vec<Vec<std::path::PathBuf>>,
    out: u32,
    /// What each peer still in shows after the game (`game::score`).
    summaries: Vec<game::score::Summary>,
    /// Each world's players: all the tribute each sent and received, and whom each is at war
    /// with, a bit each.
    diplomacy: Vec<Vec<([i32; 2], u32)>>,
    /// For each order to train a citizen, how many units its person had then and how many it
    /// had had by the end, the dead too.
    trained: Vec<(usize, usize)>,
    /// How many units each peer's person may have.
    caps: Vec<Option<u32>>,
    /// The world's players, nature among them.
    slots: u8,
    /// How long after the last cable came out somebody was told of a removal, in milliseconds.
    removed_after: Option<u64>,
    /// The most physics ticks one peer's world ran in a frame.
    stride: u32,
    /// Each world's combat handicap level, and the damage the first peer's people dealt to
    /// computer players and took from them.
    levels: Vec<u8>,
    across: (i32, i32),
}

/// The whole state of each peer after its last steps, so that a difference names its parts
/// though the other world has gone on: from a difference on, which lasts in a real split.
struct Recent(Vec<std::collections::VecDeque<(u32, u32, Digest, u64)>>);

impl Recent {
    fn new(count: usize) -> Recent {
        assert!((1..=8).contains(&count), "a party");
        Recent(vec![std::collections::VecDeque::new(); count])
    }

    /// Peer `at` stepped from the first tick to the second; `beside` is its computer players.
    fn keep(&mut self, at: usize, (from, to): (u32, u32), (digest, beside): (Digest, u64)) {
        assert!(from < to, "a step forward");
        let steps = &mut self.0[at];
        assert!(steps.back().is_none_or(|last| last.1 <= from), "in order");
        steps.push_back((from, to, digest, beside));
        if steps.len() > 64 {
            steps.pop_front();
        }
        assert!(steps.len() <= 64, "the last few");
    }

    /// Where peer `at` first parted from each other peer, the parts that differ at each tick
    /// both stopped at from there, and each one's steps around it.
    fn split(&self, at: usize) -> String {
        assert!(at < self.0.len(), "a peer");
        let mut text = String::new();
        for (other, steps) in self.0.iter().enumerate().filter(|(other, _)| *other != at) {
            let mut shown = 0;
            for (from, to, mine, beside) in &self.0[at] {
                let Some((began, _, theirs, others)) = steps.iter().find(|s| s.1 == *to) else {
                    continue;
                };
                let parts: Vec<_> = theirs.differing(mine).collect();
                if (!parts.is_empty() || beside != others) && shown < 8 {
                    shown += 1;
                    let thinking = if beside == others { "" } else { " and the computer players" };
                    text += &format!("tick {to}: {parts:?}{thinking}; ");
                    text += &format!("{at} from {from}, {other} from {began}\n");
                }
            }
            if shown == 0 {
                text += &format!("no tick kept of {at} and {other} differs\n");
            }
        }
        text
    }
}

/// The other game's tick to every guest.
fn neighbours_ticks(other_game: &std::net::UdpSocket, peers: &mut [Option<Peer>]) {
    let guests = peers.iter_mut().flatten().filter_map(|p| p.playing().guest_address());
    let told = guests.map(|address| neighbours_tick(other_game, address)).count();
    assert!(told < peers.len(), "the host is nobody's guest");
}

/// Each started game's peer on its world, in `trouble`'s network.
fn peers_of(
    started: Vec<Started>,
    worlds: &[Box<World<'_>>],
    trouble: Trouble,
    seed: u64,
) -> Vec<Option<Peer>> {
    let count = started.len();
    assert_eq!(count, worlds.len(), "a world each");
    let mut peers = Vec::new();
    for (at, started) in started.into_iter().enumerate() {
        let mut peer = crate::lan_peer(started, Some(&worlds[at])).unwrap();
        let mut weather = Weather::new(seed ^ (at as u64) << 32);
        let percent = |name: &str, set: u32| asked(name, set).max(set);
        weather.lost = percent("EE_PARTY_LOST", trouble.lost);
        weather.repeated = percent("EE_PARTY_REPEATED", trouble.repeated);
        weather.late = percent("EE_PARTY_LATE", trouble.late);
        peer.playing().set_weather(Some(weather));
        peers.push(Some(peer));
    }
    assert_eq!(peers.len(), count, "a peer each");
    peers
}

/// The worlds' ticks together at the last frame, and for how many frames they have stood.
#[derive(Default)]
struct Still {
    ticks: u32,
    frames: u32,
}

impl Still {
    /// The told clock does not wait for the machine: where the system is slow to hand the
    /// datagrams on, seconds of it would pass in a moment and a peer be removed for lagging.
    /// Worlds that have not moved for longer than a period give the system real time.
    fn wait(&mut self, worlds: &[Box<World<'_>>]) {
        let ticks = worlds.iter().map(|w| w.tick()).sum();
        self.frames = if ticks == self.ticks { self.frames + 1 } else { 0 };
        self.ticks = ticks;
        if self.frames > STILL_FRAMES {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(self.ticks, ticks, "as they stand");
        assert!(!worlds.is_empty(), "a party");
    }
}

/// The host goes on 2 s after its game paused.
fn end_the_pause(peers: &mut [Option<Peer>], unpause: &mut Option<u64>, now: u64) {
    let hosting = peers.iter_mut().flatten().find(|p| p.hosts_pause());
    if let Some(host) = hosting {
        if host.paused() && unpause.is_none() {
            *unpause = Some(now + 2000);
        }
        if unpause.is_some_and(|at| at <= now) {
            host.set_paused(false);
            *unpause = None;
        }
    }
    assert!(unpause.is_none_or(|at| at > now), "still to come");
    assert!(unpause.is_none_or(|at| at <= now + 2000), "soon");
}

/// The cable of the peer comes out, or it leaves and its word of it is lost: whether its machine
/// is gone from the party. A joiner whose cable is out plays on by itself.
fn unplug(peer: &mut Option<Peer>, happening: Happening) -> bool {
    let unheard = matches!(happening, Happening::LeaveUnheard(_));
    if let Some(leaver) = peer.as_mut().filter(|_| unheard) {
        leaver.playing().pass(0, true);
        leaver.playing().leave_stepped();
    }
    // One whose world alone parted keeps its cable, and is there to be voted out.
    let linked = matches!(happening, Happening::Stray(_));
    let gone = unheard || (!linked && peer.as_ref().is_some_and(Peer::runs_server));
    if gone {
        *peer = None;
    }
    assert!(!unheard || peer.is_none(), "a leaver goes");
    assert!(gone || peer.is_some(), "a joiner cut off stays, and one still linked");
    gone
}

/// `player`'s world parts from everyone's, where `happening` says so.
fn stray(world: &mut World<'_>, player: u8, happening: Happening) {
    assert_ne!(player, 0, "a person");
    if matches!(happening, Happening::Stray(_)) {
        let home = world.units().iter().find(|u| u.alive && u.owner == player).expect("a unit");
        let (x, y) = (home.x, home.y);
        let made = world.spawn(player, CLUBMAN, x, y, None);
        assert!(made.is_ok(), "a Clubman of its own");
    }
}

/// The peer on its way out, if any, a frame further: gone once its last tick is answered. A host
/// voted out of its own game goes too, telling the others as it does.
fn go_on_leaving(peers: &mut [Option<Peer>], leaving: &mut Option<(usize, u32)>) {
    let voted_out = |p: &Option<Peer>| p.as_ref().is_some_and(|p| p.over && p.runs_server());
    if let (None, Some(at)) = (*leaving, peers.iter().position(voted_out)) {
        peers[at].as_mut().expect("found").playing().leave_stepped();
        *leaving = Some((at, 0));
    }
    if let Some((at, waited)) = leaving {
        *waited += FRAME_MS;
        let peer = peers[*at].as_mut().expect("leaving").playing();
        if peer.leave_step(FRAME_MS, *waited) {
            assert!(*waited < 3000, "everyone here answered the last tick");
            peers[*at] = None;
            *leaving = None;
        }
    }
    assert!(leaving.is_none_or(|(at, _)| peers[at].is_some()), "still answering");
}

/// The host asks everyone for a save, its own or an automatic one.
fn ask_for_a_save(peers: &mut [Option<Peer>], automatic: bool) {
    let host = peers.iter_mut().flatten().find(|p| p.runs_server()).unwrap();
    let name = if automatic { "AutoSave party.ees" } else { "party.ees" };
    let by = if automatic { Asked::Automatic } else { Asked::Screen };
    assert!(host.request_save(name, by), "asked");
    assert!(peers.len() > 1, "a party");
}

/// `peer` pauses the game when it hosts, and asks its host to otherwise.
fn pause(peer: &mut Peer) {
    if peer.hosts_pause() {
        peer.set_paused(true);
    } else {
        assert!(peer.request_pause(), "asked");
    }
}

/// Plays `started` until the peers still in reach `ticks`, with `happenings` by the first peer's
/// tick; every tick two worlds share must give one checksum, which names the differing parts
/// when it does not.
fn play(
    started: Vec<Started>,
    (seed, ticks): (u64, u32),
    trouble: Trouble,
    happenings: &[(u32, Happening)],
) -> Played {
    let seed = std::env::var("EE_PARTY_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(seed);
    // What plays a failed game again: both are read back from the environment.
    let about = format!(
        "EE_PARTY_SEED={seed} EE_PARTY_GAME={} on {:?}",
        started[0].seed,
        started[0].build.file()
    );
    eprintln!("{about}");
    let mut machines: Vec<Machine> = started.iter().map(Machine::of).collect();
    let count = machines.len();
    let mut recent = Recent::new(count);
    let always = asked("EE_PARTY_DIGESTS", 0) != 0;
    let mut worlds = Vec::new();
    let mut players = Vec::new();
    for machine in &mut machines {
        let Machine { options, sim, data, script } = machine;
        let setup = crate::computer_setup(sim);
        let mut world = sim.world().unwrap();
        crate::resume_table(options, Some(&mut world)).unwrap();
        let beside = crate::scenario_players(
            (Some(&mut world), data.as_ref(), Some(setup)),
            script.as_mut(),
            options,
        );
        worlds.push(world);
        players.push(beside.unwrap());
    }
    let people: Vec<u8> = started.iter().map(|s| s.own).collect();
    if trouble.flying {
        worlds.iter_mut().for_each(|world| give_the_fastest(world, &people));
    }
    if trouble.clash {
        worlds.iter_mut().for_each(|world| set_fighting(world, &people));
    }
    let tables: Vec<_> = started.iter().map(|s| s.table.clone()).collect();
    let mut saves = vec![Vec::new(); count];
    // None once gone: a machine that left frees the port the next host opens.
    let (mut peers, mut tapes) = recorded::peers_of(started, (&worlds, &players), trouble, seed);
    let mut state = seed;
    let mut notes: Vec<Vec<Note>> = vec![Vec::new(); count];
    let mut sessions: Vec<_> = (0..count).map(|_| crate::session::Session::new()).collect();
    let (mut gone, mut cut) = (vec![false; count], vec![false; count]);
    let mut seen: BTreeMap<u32, (u32, Option<Digest>)> = BTreeMap::new();
    let (mut compared, mut next, mut unpause) = (0, 0, None);
    let (mut resigning, mut training, mut orders) = (None, None, Vec::new());
    let mut stalled = vec![0u64; count];
    let (mut cut_at, mut removed_after, mut stride) = (0, None, 0);
    // Who is leaving, and for how long.
    let mut leaving: Option<(usize, u32)> = None;
    // Four times the game's own time at most: pauses, losses and an election fit.
    let frames_max = (ticks * 50 / FRAME_MS) * 4 + 12_000;
    // A difference, told a second later: whether it lasts, and whether the peers' own vote
    // finds it, says what it is.
    let mut parted: Option<(u32, usize, String)> = None;
    let (mut still, mut planned) = (Still::default(), Planned::default());
    let other_game = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
    for frame in 0..frames_max {
        if trouble.neighbour && frame % 40 == 39 && reached_by(&worlds) > 100 {
            neighbours_ticks(&other_game, &mut peers);
        }
        if let Some((found, at, text)) = &parted {
            let soon = frame < found + 1000 / FRAME_MS;
            assert!(soon, "{text}\n{}each peer was told: {notes:?}", recent.split(*at));
        }
        let now = u64::from(frame) * u64::from(FRAME_MS);
        let ahead = (0..count).filter(|&at| !gone[at] && !cut[at]).map(|at| worlds[at].tick());
        let reached = ahead.clone().max().unwrap_or(0);
        still.wait(&worlds);
        if ahead.min().is_none_or(|least| least >= ticks) {
            break;
        }
        if let Some((_, happening)) = happenings.get(next).filter(|h| h.0 <= reached) {
            next += 1;
            eprintln!("{now} ms, at {reached}: {happening:?}");
            match *happening {
                Happening::Pause(at) => pause(peers[at].as_mut().expect("here")),
                Happening::Leave(at) => {
                    peers[at].as_mut().expect("here").playing().leave_stepped();
                    (gone[at], leaving) = (true, Some((at, 0)));
                }
                Happening::Resign(at) => resigning = Some(at),
                Happening::Train(at) => {
                    let order = train(&worlds[at], people[at]);
                    training = Some((at, order.expect("a hall that trains a citizen")));
                    let had = owned(&worlds[at], people[at]);
                    orders.push((at, had.len(), had));
                }
                Happening::Cut(at) | Happening::LeaveUnheard(at) | Happening::Stray(at) => {
                    (cut[at], cut_at, removed_after) = (true, now, None);
                    stray(&mut worlds[at], people[at], *happening);
                    planned.linked |= u32::from(matches!(happening, Happening::Stray(_))) << at;
                    gone[at] |= unplug(&mut peers[at], *happening);
                }
                Happening::Stall(at, milliseconds) => stalled[at] = now + milliseconds,
                Happening::Save => ask_for_a_save(&mut peers, false),
                Happening::AutoSave => ask_for_a_save(&mut peers, true),
                Happening::PressSave(at) | Happening::QuickSave(at) => {
                    let quick = matches!(happening, Happening::QuickSave(_));
                    let own = (&mut sessions[at], people[at]);
                    saves::press(quick, own, &mut peers[at], &mut worlds[at]);
                }
                _ => planned.plan(*happening, (&mut peers, &people), (frame, &mut cut)),
            }
        }
        go_on_leaving(&mut peers, &mut leaving);
        end_the_pause(&mut peers, &mut unpause, now);
        for at in 0..count {
            let out = planned.unplugged(at, cut[at], now);
            if trouble.own_saves && !gone[at] {
                saves::watch(at, &mut sessions[at], &mut peers[at], &worlds[at]);
            }
            let Some(peer) = peers[at].as_mut().filter(|p| !p.over && !gone[at]) else {
                gone[at] = true;
                continue;
            };
            if now < stalled[at] {
                peer.playing().pass(FRAME_MS, out);
                continue;
            }
            let mut actions = Vec::new();
            let quiet = trouble.quiet.is_some_and(|from| from <= reached);
            if draw(&mut state, 20) == 0 && !quiet {
                actions.extend(order(&worlds[at], people[at], &mut state));
            }
            actions.extend(training.take_if(|(who, _)| *who == at).map(|(_, order)| order));
            actions.extend(resigning.take_if(|who| *who == at).map(|_| Action::Concede));
            let hello = draw(&mut state, 4000) == 0 && !quiet;
            let (peace, lines) = planned.due((at, frame), peer.paused(), hello);
            actions.extend(peace);
            peer.playing().pass(FRAME_MS, out);
            let (computers, running) = &mut players[at];
            let mut scenario = lockstep::Scenario {
                computers: computers.as_mut(),
                triggers: running.as_mut().map(|r| &mut r.triggers),
                events: None,
            };
            let before = worlds[at].tick();
            let told = peer.step(now, (&mut worlds[at], &mut scenario), (&actions, &lines));
            tapes.take(at, peer, &worlds[at]);
            if told.iter().any(|n| matches!(n, Note::Removed { .. })) && !cut[at] {
                removed_after = removed_after.or(Some(now - cut_at));
            }
            print_told(&told, (now, at, worlds[at].tick()));
            for note in &told {
                if let (Note::Save { name, autosave, .. }, Some(table)) = (note, &tables[at]) {
                    if trouble.own_saves && at + 1 == count {
                        saves::refused(&worlds[at], table, seed);
                        continue;
                    }
                    // As `crate::save_shared` refuses, with a message, on every machine alike.
                    if trouble.own_saves && worlds[at].units_waiting() {
                        continue;
                    }
                    saves[at].push(resume::write(&worlds[at], table, (seed, at), name));
                    if *autosave && trouble.from_save {
                        resume::go_on_from(saves[at].last().unwrap(), &mut worlds[at]);
                    }
                }
            }
            // A save may be asked for after any tick (it stopped the game while this assumed that
            // nothing waits then).
            let _ = worlds[at].units_waiting();
            notes[at].extend(told.into_iter().filter(|n| !matches!(n, Note::Lag { .. })));
            // A peer dropped for lagging plays another game from here: not one to compare.
            let here = (0..count).filter(|&at| !gone[at] && !cut[at]);
            let late = here.map(|at| people[at]).find(|&player| lagged(&notes[at], player));
            assert_eq!(late, None, "a player removed for lagging: {about}; {notes:?}");
            let world = &worlds[at];
            let asked = orders.iter_mut().filter(|o| o.0 == at);
            asked.for_each(|(_, _, had)| had.append(&mut owned(world, people[at])));
            // A peer cut off goes on alone after a while: its game is another one.
            if world.tick() == before || cut[at] {
                continue;
            }
            stride = stride.max(world.tick() - before);
            let counters = OriginalCounters::default();
            let sum = world.original_checksum(counters);
            // The whole state now and then, the original's checksum always.
            let tick = world.tick();
            let digest = (tick % WHOLE_TICKS == 0).then(|| Digest::of(world));
            // Whole states are slow to take: from a difference on, or when asked.
            if parted.is_some() || always {
                let (computers, running) = &players[at];
                let whole = Digest::of(world);
                let whole = running.as_ref().map_or(whole, |r| whole.with_triggers(&r.triggers));
                let beside = computers.as_ref().map_or(0, |computers| computers.hash(0));
                recent.keep(at, (before, tick), (whole, beside));
            }
            let Some((first, whole)) = seen.get(&tick) else {
                seen.insert(tick, (sum, digest));
                continue;
            };
            let parts = |theirs: &Digest, mine: &Digest| theirs.differing(mine).collect::<Vec<_>>();
            if let (Some(whole), Some(digest)) = (whole, &digest) {
                let differing = parts(whole, digest);
                let split = || format!("{about}\n{}", recent.split(at));
                assert_eq!(differing, [], "peer {at} at tick {tick}: {}", split());
            }
            if *first != sum && parted.is_none() {
                parted = Some((frame, at, format!("peer {at} differs at tick {tick}: {about}")));
            }
            compared += 1;
        }
    }
    if let Some((_, at, text)) = &parted {
        panic!("{text}\n{}what each peer was told: {notes:?}", recent.split(*at));
    }
    let playing: Vec<usize> = (0..count).filter(|&at| !gone[at] && !cut[at]).collect();
    all_reached(&worlds, &playing, ticks, &notes);
    tapes.watch(&sums(&worlds, &mut players));
    let trained = orders.iter().map(|(_, before, had)| (*before, had.len())).collect();
    let ended = Played::ended(&mut worlds, &people, &playing);
    Played { notes, playing, compared, seen, saves, trained, removed_after, stride, ..ended }
}

impl Played {
    /// What `worlds`, whose `people` sit at them, say at the end, `playing` still playing; the
    /// rest empty.
    fn ended(worlds: &mut [Box<World<'_>>], people: &[u8], playing: &[usize]) -> Played {
        assert_eq!(worlds.len(), people.len(), "a seat each");
        let last = playing.first().map(|&at| &worlds[at]);
        let is_out = |p: &u8| last.is_some_and(|w| w.player(*p).is_none_or(|p| p.defeated));
        let seats = 1..last.map_or(1, |w| w.player_count());
        Played {
            notes: Vec::new(),
            ticks: worlds.iter().map(|w| w.tick()).collect(),
            playing: Vec::new(),
            compared: 0,
            seen: BTreeMap::new(),
            saves: Vec::new(),
            out: seats.filter(is_out).fold(0, |m, p| m | 1 << p),
            summaries: playing.iter().map(|&at| worlds[at].summarize(people[at], [0; 5])).collect(),
            diplomacy: worlds.iter().map(|w| diplomacy(w)).collect(),
            trained: Vec::new(),
            caps: worlds.iter().zip(people).map(|(w, own)| w.population_cap(*own)).collect(),
            slots: worlds[0].player_count(),
            levels: worlds.iter().map(|w| w.handicap_level()).collect(),
            across: across(&worlds[0]),
            removed_after: None,
            stride: 0,
        }
    }
}

/// The tribute each player of `world` sent and received, and its enemies.
fn diplomacy(world: &World<'_>) -> Vec<([i32; 2], u32)> {
    let count = world.player_count();
    assert!(count <= 17, "nature and sixteen seats at most");
    let of = |player: u8| {
        let tributes = &world.player(player).expect("a player").tributes;
        let enemies = (0..count).filter(|&o| o != player && world.at_war(player, o));
        let total = |row: usize| -> i32 { tributes[row].iter().sum() };
        let rows = [game::player_records::TRIBUTE_SENT, game::player_records::TRIBUTE_RECEIVED];
        (rows.map(total), enemies.fold(0, |mask, o| mask | 1 << o))
    };
    (0..count).map(of).collect()
}

/// Each world's tick and checksum, its computer players and triggers with it.
fn sums(worlds: &[Box<World<'_>>], players: &mut [Beside<'_, '_>]) -> Vec<(u32, u64)> {
    assert_eq!(worlds.len(), players.len(), "players to every world");
    let mut sums = Vec::new();
    for (world, (computers, running)) in worlds.iter().zip(players) {
        let triggers = running.as_mut().map(|r| &mut r.triggers);
        let computers = computers.as_mut();
        let all = lockstep::Scenario { computers, triggers, events: None };
        sums.push((world.tick(), lockstep::Players::checksum(&all, world)));
    }
    assert_eq!(sums.len(), worlds.len(), "a sum a world");
    sums
}

/// The computer players and the triggers beside a world.
type Beside<'a, 's> = (Option<game::computer::Computers<'a>>, Option<crate::triggers::Running<'s>>);

/// The damage people dealt to computer players and took from them in `world`.
fn across(world: &World<'_>) -> (i32, i32) {
    let side = |computers: bool| {
        (1..world.player_count()).filter(move |p| world.is_computer(*p) == computers)
    };
    let of = |owners: bool| -> i32 {
        side(owners).map(|o| side(!owners).map(|by| world.damage_dealt(o, by)).sum::<i32>()).sum()
    };
    let (dealt, taken) = (of(true), of(false));
    assert!(dealt >= 0 && taken >= 0, "damage adds up");
    (dealt, taken)
}

/// Whether a peer's `notes` say that `player` was removed for not answering in time.
fn lagged(notes: &[Note], player: u8) -> bool {
    assert!(player != 0, "the world is nobody's");
    let late = Note::Removed { player, reason: lockstep::wire::Removal::Lagging };
    notes.contains(&late)
}

/// Everyone still `playing` got to `ticks`.
fn all_reached(worlds: &[Box<World<'_>>], playing: &[usize], ticks: u32, notes: &[Vec<Note>]) {
    assert_eq!(worlds.len(), notes.len(), "a seat each");
    assert!(playing.len() <= worlds.len(), "of those seated");
    for &at in playing {
        let tick = worlds[at].tick();
        assert!(tick >= ticks, "peer {at} at {tick}: {:?}", notes[at]);
    }
    if playing.is_empty() {
        eprintln!("nobody plays on: {notes:?}");
    }
}

/// What peer `at` was told at `now` and `tick`, but chat, lag and saves, for a failure's output.
fn print_told(told: &[Note], (now, at, tick): (u64, usize, u32)) {
    assert!(at < 8, "a room's seat");
    assert!(told.len() < 1 << 16, "a frame's notes");
    let plain = |n: &&Note| !matches!(n, Note::Said { .. } | Note::Lag { .. } | Note::Save { .. });
    for note in told.iter().filter(plain) {
        eprintln!("{now} ms, peer {at} at {tick}: {note:?}");
    }
}

/// `player`'s living units, by id: a citizen comes out a man or a woman, two classes.
fn owned(world: &World<'_>, player: u8) -> BTreeSet<u32> {
    world.units().iter().filter(|u| u.alive && u.owner == player).map(|u| u.id).collect()
}

/// The order that trains a citizen for `player`, if a building of theirs may take it now.
fn train(world: &World<'_>, player: u8) -> Option<Action> {
    let mine = || world.units().iter().filter(|u| u.alive && u.owner == player);
    mine().find_map(|building| {
        let classes = mine()
            .map(|u| u.class)
            .filter(|&c| world.trains_citizens(building.class) && c != building.class);
        let mut open = classes.filter(|&c| world.train_refusal(player, building.id, c).is_none());
        open.next().map(|class| Action::Train { building: building.id, class })
    })
}

/// The length of a game: the suite's, or a longer one asked for.
pub(super) fn length(ticks: u32) -> u32 {
    asked("EE_PARTY_TICKS", ticks).max(ticks)
}

/// The number the environment's `name` gives, or `default`.
pub(super) fn asked(name: &str, default: u32) -> u32 {
    assert!(name.starts_with("EE_PARTY_"), "a switch of these tests");
    std::env::var(name).ok().and_then(|text| text.parse().ok()).unwrap_or(default)
}

/// Whether the user's game data is here.
pub(super) fn data() -> bool {
    here().join("game/data/db").exists()
}

/// Nobody was removed, dropped or left without the game, at any peer still in it.
fn undisturbed(played: &Played) {
    for &at in &played.playing {
        let bad = played.notes[at].iter().find(|n| {
            n.ends()
                || matches!(
                    n,
                    Note::Removed { .. } | Note::HostRemoved { .. } | Note::Migrated { .. }
                )
        });
        assert_eq!(bad, None, "peer {at}");
    }
}

/// Eight people fill the room and play a random map on a good network: everyone agrees at every
/// tick and nobody is removed.
#[test]
fn eight_people_play_a_random_map() {
    if !data() {
        return;
    }
    let Some(started) = meet(&Table { people: 8, ..Table::default() }) else { return };
    let ticks = length(1200);
    let played = play(started, (8, ticks), Trouble::default(), &[(400, Happening::Pause(3))]);
    undisturbed(&played);
    assert_eq!(played.playing.len(), 8);
    // The room's 500 is shared: 62 each and the civilizations' bonuses (0053b728).
    eprintln!("unit caps: {:?}", played.caps);
    assert!(played.caps.iter().all(|cap| cap.is_some_and(|cap| (62..125).contains(&cap))));
    assert!(played.compared * 8 > ticks, "compared at {} ticks", played.compared);
}

/// Two joiners whose worlds are built before the host goes on to build its own: their 0x5e
/// reach the host while it still connects, and their orders must reach its world all the same.
/// The host once lost such a seat, ran none of that joiner's orders and removed it at the
/// first vote (2026-12-20, a Mac host and a PC).
#[test]
fn joiners_that_load_at_once_keep_their_seats() {
    if !data() {
        return;
    }
    let table = Table { people: 3, computers: 2, quick: true, ..Table::default() };
    let Some(started) = meet(&table) else { return };
    undisturbed(&play(started, (9, length(800)), Trouble::default(), &[]));
}

/// Two people and a computer player, the joiner in network slot 0 as an original host's first
/// joiner is: it loads, orders its units, pauses, saves, resigns, and its recording plays back,
/// all as from any other slot.
#[test]
fn a_joiner_in_slot_0_plays_like_any_other() {
    if !data() {
        return;
    }
    let table = Table { people: 2, computers: 1, from_zero: true, ..Table::default() };
    let Some(started) = meet(&table) else { return };
    let trouble = Trouble { recorded: true, ..Trouble::default() };
    let happenings = [
        (200, Happening::Train(1)),
        (400, Happening::Pause(1)),
        (600, Happening::Save),
        (1100, Happening::Resign(1)),
    ];
    let played = play(started, (10, length(1400)), trouble, &happenings);
    undisturbed(&played);
    let (before, after) = played.trained[0];
    assert!(after > before, "its hall trained a citizen: {before} to {after}");
    assert_eq!(played.saves.iter().map(Vec::len).collect::<Vec<_>>(), [1, 1], "both saved");
    assert_ne!(played.out, 0, "it gave up");
}

/// Four people numbered from 0: the one in slot 1 leaves, then the host, and the two left, one of
/// them in slot 0, take the game over and play on.
#[test]
fn people_numbered_from_0_leave_and_take_the_game_over() {
    if !data() {
        return;
    }
    let table = Table { people: 4, computers: 1, from_zero: true, ..Table::default() };
    let Some(started) = meet(&table) else { return };
    let happenings = [(300, Happening::Leave(2)), (600, Happening::Leave(0))];
    let played = play(started, (11, length(1400)), Trouble::default(), &happenings);
    assert_eq!(played.playing, [1, 3], "{:?}", played.ticks);
}

/// While the game is paused, what a guest and the host say is heard by everyone before it goes
/// on, as the original's chat may be sent then (`GetCanSendWhilePaused`).
#[test]
fn what_is_said_while_paused_is_heard() {
    if !data() {
        return;
    }
    let Some(started) = meet(&Table { people: 3, ..Table::default() }) else { return };
    let happenings = [
        (200, Happening::Pause(0)),
        (200, Happening::SayPaused(1)),
        (400, Happening::Pause(2)),
        (400, Happening::SayPaused(0)),
    ];
    let played = play(started, (12, length(600)), Trouble::default(), &happenings);
    undisturbed(&played);
    for (at, notes) in played.notes.iter().enumerate() {
        let (mut paused, mut heard) = (false, 0);
        for note in notes {
            match note {
                Note::Paused(on) => paused = *on,
                Note::Said { text, .. } if text == PAUSED_LINE => {
                    assert!(paused, "peer {at} heard it while paused");
                    heard += 1;
                }
                _ => {}
            }
        }
        assert_eq!(heard, 2, "peer {at}: {notes:?}");
    }
}

/// Of three people, one says a line to its enemies, one to its allies, one to a single person
/// and one to everyone: each is heard by those it was for, and by who said it.
#[test]
fn a_line_is_heard_by_whom_it_is_for() {
    if !data() {
        return;
    }
    let Some(started) = meet(&Table { people: 3, ..Table::default() }) else { return };
    let happenings = [
        (100, Happening::Peace(1, 2)),
        (250, Happening::SayTo(1, 1, 2)),
        (300, Happening::SayTo(1, 2, 2)),
        (350, Happening::SayTo(1, 3, 0)),
        (400, Happening::SayTo(1, 0, 0)),
        (450, Happening::SayTo(0, 3, 2)),
    ];
    let trouble = Trouble { quiet: Some(0), ..Trouble::default() };
    let played = play(started, (13, length(600)), trouble, &happenings);
    undisturbed(&played);
    let heard = |at: usize| {
        let said = played.notes[at].iter().filter_map(|n| match n {
            Note::Said { player, text, .. } => Some((*player, text.as_str())),
            _ => None,
        });
        said.collect::<Vec<_>>()
    };
    let (allies, enemies, one, all) = ((2, "type 1"), (2, "type 2"), (2, "type 3"), (2, "type 0"));
    let hosts = (1, "type 3");
    assert_eq!(heard(0), [enemies, one, all, hosts], "at war with the speaker, and named");
    assert_eq!(heard(1), [allies, enemies, one, all], "what one says oneself");
    assert_eq!(heard(2), [allies, all, hosts], "at peace with the speaker");
}

/// A tribute and an offer of peace from the host and from a guest reach everyone: each world has
/// the same amounts sent and received, and the peace on the side of who offered it, on both
/// sides where the other offered it too.
#[test]
fn tributes_and_offers_from_each_side_reach_everyone() {
    if !data() {
        return;
    }
    let Some(started) = meet(&Table { people: 3, ..Table::default() }) else { return };
    let people: Vec<u8> = started.iter().map(|s| s.own).collect();
    let happenings = [
        (100, Happening::Give(0, 1, 10)),
        (150, Happening::Give(1, 0, 20)),
        (200, Happening::Give(2, 1, 40)),
        (250, Happening::Offer(0, 1)),
        (300, Happening::Offer(1, 0)),
        (350, Happening::Offer(2, 0)),
    ];
    let trouble = Trouble { quiet: Some(0), ..Trouble::default() };
    let played = play(started, (14, length(600)), trouble, &happenings);
    undisturbed(&played);
    let [a, b, c] = [0, 1, 2].map(|at: usize| usize::from(people[at]));
    for (at, world) in played.diplomacy.iter().enumerate() {
        assert_eq!(world, &played.diplomacy[0], "peer {at}");
        assert_eq!([a, b, c].map(|p| world[p].0[0]), [10, 20, 40], "sent: {world:?}");
        assert_eq!([a, b, c].map(|p| world[p].0[1]), [20, 50, 0], "received: {world:?}");
        let war = |one: usize, other: usize| world[one].1 >> other & 1 == 1;
        assert!(!war(a, b) && !war(b, a), "peace on both sides: {world:?}");
        assert!(!war(c, a) && war(a, c), "offered by one side only: {world:?}");
        assert!(war(b, c) && war(c, b), "nobody offered: {world:?}");
    }
}

/// Three people and five computer players on a bad network (a tenth of the datagrams lost, a
/// tenth repeated, a fifth late and out of order): slower, but agreed, and nobody is removed.
#[test]
fn a_bad_network_slows_the_party_and_breaks_nothing() {
    if !data() {
        return;
    }
    let table = Table { people: 3, computers: 5, ..Table::default() };
    let Some(started) = meet(&table) else { return };
    let trouble = Trouble { lost: 10, repeated: 10, late: 20, ..Trouble::default() };
    let happenings =
        [(300, Happening::Pause(0)), (600, Happening::Save), (900, Happening::Pause(2))];
    let played = play(started, (3, length(1500)), trouble, &happenings);
    undisturbed(&played);
    for at in 0..3 {
        let saves = played.notes[at].iter().filter(|n| matches!(n, Note::Save { .. })).count();
        assert_eq!(saves, 1, "peer {at} saves once: {:?}", played.notes[at]);
    }
}

/// A tenth of the datagrams lost, both ways, some repeated and some late, with a pause, a
/// save and a person leaving: every peer that stays is asked to save once and writes it, and
/// every checksum agrees, so the messages a peer must not miss (the save request, the pause, the
/// leave) are resent as the original's guaranteed delivery resends them. Not more is lost: a
/// client that hears none of the four resends of a late tick is removed as lagging by the
/// original's own rules (`notes/network_messages.md` 4.3), which at a quarter lost happens to
/// some runs in ten.
/// A seed does not replay a run exactly: the time the room took sets when the game's host
/// first sends, and so which datagrams are the ones lost.
#[test]
fn a_lossy_link_loses_no_save_pause_or_leave() {
    if !data() {
        return;
    }
    let table = Table { people: 4, computers: 1, ..Table::default() };
    let Some(started) = meet(&table) else { return };
    let trouble = Trouble { lost: 10, repeated: 10, late: 20, ..Trouble::default() };
    let happenings =
        [(300, Happening::Pause(1)), (500, Happening::Leave(3)), (700, Happening::Save)];
    let played = play(started, (71, length(1200)), trouble, &happenings);
    assert_eq!(played.playing, [0, 1, 2], "{:?}", played.ticks);
    for at in 0..3 {
        let saves = played.notes[at].iter().filter(|n| matches!(n, Note::Save { .. })).count();
        assert_eq!(saves, 1, "peer {at} saves once: {:?}", played.notes[at]);
        assert_eq!(played.saves[at].len(), 1, "peer {at} wrote its save");
    }
}

/// People go one after another: one leaves, one's cable comes out, then the host leaves and
/// those left take the game over and play on together.
#[test]
fn people_go_and_the_rest_play_on() {
    if !data() {
        return;
    }
    let table = Table { people: 5, computers: 1, ..Table::default() };
    let Some(started) = meet(&table) else { return };
    let happenings = [
        (200, Happening::Leave(4)),
        (400, Happening::Cut(3)),
        (1200, Happening::Leave(0)),
        (1800, Happening::Pause(1)),
    ];
    let trouble = Trouble { lost: 5, repeated: 5, late: 10, ..Trouble::default() };
    let played = play(started, (5, length(2600)), trouble, &happenings);
    assert_eq!(played.playing, [1, 2], "{:?}", played.ticks);
    for at in [1, 2] {
        let notes = &played.notes[at];
        assert!(notes.iter().any(|n| matches!(n, Note::Migrated { .. })), "{notes:?}");
        let left = notes.iter().filter(|n| matches!(n, Note::Removed { .. })).count();
        assert_eq!(left, 2, "two people lost: {notes:?}");
    }
}

/// The host's cable comes out: nobody is told, so the others wait out the silence, elect a host
/// and play on.
#[test]
fn a_host_that_vanishes_is_replaced() {
    if !data() {
        return;
    }
    let Some(started) = meet(&Table { people: 4, ..Table::default() }) else { return };
    let cut = [(300, Happening::Cut(0)), (900, Happening::Leave(3))];
    let played = play(started, (4, length(1500)), Trouble::default(), &cut);
    assert_eq!(played.playing, [1, 2], "{:?}", played.ticks);
    assert!(played.notes[2].iter().any(|n| matches!(n, Note::Migrated { .. })));
}

/// The host's cable comes out with a NeoEE in the lowest seat left (a guest that writes from
/// any port, which the host marked): the port behind it takes the game over, and when that one
/// is lost too, the next port does, by the marks of the first host. When the last port leaves,
/// the marked one plays on alone; with nobody but marked ones, the first of them is elected, as
/// before. The seats and a room without a stranger are `a_host_that_vanishes_is_replaced`.
#[test]
fn a_port_takes_over_before_a_neoee() {
    if !data() {
        return;
    }
    type Case = (usize, &'static [usize], &'static [(u32, Happening)], &'static [usize], usize);
    let cases: [Case; 4] = [
        (4, &[1], &[(300, Happening::Cut(0)), (900, Happening::Cut(2))], &[1, 3], 3),
        (3, &[1], &[(300, Happening::Cut(0)), (900, Happening::Leave(2))], &[1], 1),
        (3, &[1, 2], &[(300, Happening::Cut(0))], &[1, 2], 1),
        (3, &[2], &[(300, Happening::Cut(0))], &[1, 2], 1),
    ];
    for (at, (people, strangers, happenings, playing, last)) in (81u64..).zip(cases) {
        let table = Table { people, strangers: strangers.to_vec(), ..Table::default() };
        let Some(started) = meet(&table) else { return };
        let owns: Vec<u8> = started.iter().map(|s| s.own).collect();
        let trouble = Trouble::default();
        let played = play(started, (at, length(2_000)), trouble, happenings);
        assert_eq!(played.playing, playing, "case {at}: {:?}", played.ticks);
        for peer in playing {
            let told = elected(&played.notes[*peer]);
            assert_eq!(told.last(), Some(&Some(owns[last])), "case {at}, {peer}: {told:?}");
        }
    }
}

/// The marks in a full room, and in a saved game started again: the first port left is elected,
/// past the marked ones before it.
#[test]
fn a_full_room_and_a_saved_game_elect_a_port_too() {
    if !data() {
        return;
    }
    let strangers = vec![1, 2, 3, 5, 7];
    let table = Table { people: 8, strangers, ..Table::default() };
    let Some(started) = meet(&table) else { return };
    let own = started[4].own;
    let cut = [(300, Happening::Cut(0))];
    let played = play(started, (85, length(900)), Trouble::default(), &cut);
    assert_eq!(played.playing, [1, 2, 3, 4, 5, 6, 7], "{:?}", played.ticks);
    assert!(played.notes[1..].iter().all(|n| elected(n).last() == Some(&Some(own))));
    let table = Table { people: 3, strangers: vec![1], ..Table::default() };
    let save = [(300, Happening::Save)];
    let whole = play(meet(&table).expect("a room"), (86, length(600)), Trouble::default(), &save);
    let again = Table { save: Some(whole.saves[0][0].clone()), ..table };
    let started = meet(&again).expect("the save's room");
    let own = started[2].own;
    let played = play(started, (87, 2_000), Trouble::default(), &[(900, Happening::Cut(0))]);
    assert_eq!(played.playing, [1, 2], "{:?}", played.ticks);
    assert!(played.notes[1..].iter().all(|n| elected(n).last() == Some(&Some(own))));
}

/// A cable that comes out while everyone loads, or while the game is paused, costs the party
/// that person and nothing else: the others start, or go on after the pause, and play.
#[test]
fn a_person_who_vanishes_loading_or_paused_holds_nobody_up() {
    if !data() {
        return;
    }
    let phases: [&[(u32, Happening)]; 2] =
        [&[(0, Happening::Cut(2))], &[(300, Happening::Pause(1)), (300, Happening::Cut(2))]];
    for (at, happenings) in phases.into_iter().enumerate() {
        let Some(started) = meet(&Table { people: 3, ..Table::default() }) else { return };
        let played = play(started, (6, length(900)), Trouble::default(), happenings);
        assert_eq!(played.playing, [0, 1], "phase {at}: {:?}", played.ticks);
        for peer in [0, 1] {
            let notes = &played.notes[peer];
            let gone = notes.iter().filter(|n| matches!(n, Note::Removed { .. })).count();
            assert_eq!(gone, 1, "phase {at}, peer {peer}: {notes:?}");
            assert!(!notes.iter().any(Note::ends), "phase {at}, peer {peer}: {notes:?}");
        }
    }
}

/// A person's machine that stands still for 10, 30 and 50 s of the game is waited for, as is one
/// that takes 15 s to load: nobody is removed, every world agrees at every tick from there on,
/// and the long grants after it are played a few ticks a frame, not at once.
#[test]
fn a_machine_that_stands_still_is_waited_for() {
    if !data() {
        return;
    }
    // The 30 s are a game of their own: the original's host counts them against whoever is
    // silent next (`a_second_silence_after_one_of_thirty_seconds_is_shorter`).
    let stalls: [&[(u32, Happening)]; 2] = [
        &[
            (0, Happening::Stall(1, 15_000)),
            (300, Happening::Stall(2, 10_000)),
            (800, Happening::Stall(1, 50_000)),
        ],
        &[(300, Happening::Stall(2, 30_000))],
    ];
    for stalls in stalls {
        let table = Table { people: 3, computers: 2, ..Table::default() };
        let Some(started) = meet(&table) else { return };
        let ticks = length(1400);
        let played = play(started, (12, ticks), Trouble::default(), stalls);
        undisturbed(&played);
        assert_eq!(played.playing, [0, 1, 2]);
        let stride = played.stride;
        assert!(stride <= crate::sim::TICKS_PER_FRAME_MAX, "{stride} in a frame");
        assert!(played.compared > ticks, "every tick: {}", played.compared);
    }
}

/// A cable that comes back in after 5 and 15 s, a guest's and the host's, costs nobody the game:
/// the ticks wait for it, as NeoEE's 25 s of silence and the host's 57.6 s are not up, and
/// everyone goes on in step.
#[test]
fn a_cable_back_in_time_costs_nobody_the_game() {
    if !data() {
        return;
    }
    for who in [1, 0] {
        let Some(started) = meet(&Table { people: 3, computers: 1, ..Table::default() }) else {
            return;
        };
        let out = [(300, Happening::Unplug(who, 5_000)), (600, Happening::Unplug(who, 15_000))];
        let played = play(started, (71, length(1_000)), Trouble::default(), &out);
        undisturbed(&played);
        assert_eq!(played.playing, [0, 1, 2], "{who}: {:?}", played.ticks);
        let warned = |notes: &Vec<Note>| {
            notes.iter().any(|n| matches!(n, Note::HostSilent { left_ms: Some(_) }))
        };
        assert!(warned(&played.notes[if who == 0 { 2 } else { who }]), "told of the silence");
    }
}

/// A guest's cable out for 40 s is past its 25 s of silence: it takes the host as lost, elects,
/// and at last plays on alone, though its cable is back in, while the others wait for it until
/// the host removes it, and go on in step. So it is between originals, whose client cannot come
/// back to a game it has left.
#[test]
fn a_cable_back_too_late_leaves_its_person_alone() {
    if !data() {
        return;
    }
    let Some(started) = meet(&Table { people: 3, ..Table::default() }) else { return };
    let own = started[2].own;
    let out = [(300, Happening::Lose(2, 40_000))];
    let played = play(started, (72, length(2_600)), Trouble::default(), &out);
    assert_eq!(played.playing, [0, 1], "{:?}", played.ticks);
    for notes in &played.notes[..2] {
        let gone = |n: &&Note| matches!(n, Note::Removed { player, .. } if *player == own);
        assert_eq!(notes.iter().filter(gone).count(), 1, "removed once: {notes:?}");
        assert_eq!(elected(notes), [], "their host stays: {notes:?}");
    }
    let theirs = &played.notes[2];
    assert_eq!(elected(theirs).last(), Some(&Some(own)), "{theirs:?}");
    assert!(!theirs.iter().any(Note::ends), "it plays on: {theirs:?}");
}

/// One of three quits midway and the others play on; then the same three meet in a new room and
/// play another game, in step.
#[test]
fn one_who_quits_plays_the_next_game() {
    if !data() {
        return;
    }
    let table = Table { people: 3, ..Table::default() };
    let Some(started) = meet(&table) else { return };
    let quits = [(300, Happening::Leave(1))];
    let played = play(started, (74, length(700)), Trouble::default(), &quits);
    assert_eq!(played.playing, [0, 2], "{:?}", played.ticks);
    let Some(started) = meet(&table) else { panic!("the next game's room") };
    let played = play(started, (75, length(600)), Trouble::default(), &[]);
    undisturbed(&played);
    assert_eq!(played.playing, [0, 1, 2], "{:?}", played.ticks);
}

/// A person whose cable comes out for good is removed when the original's host removes them
/// (`TuneForSlowNetwork`, lle:100551b1): a tick, then 57.6 s of waiting for its answer. The
/// others go on.
#[test]
fn a_person_gone_for_good_is_removed_in_the_originals_time() {
    if !data() {
        return;
    }
    let Some(started) = meet(&Table { people: 3, ..Table::default() }) else { return };
    let gone = [(300, Happening::Cut(2))];
    let played = play(started, (13, length(900)), Trouble::default(), &gone);
    assert_eq!(played.playing, [0, 1], "{:?}", played.ticks);
    let after = played.removed_after.expect("removed");
    assert!((57_000..=59_500).contains(&after), "{after} ms");
}

/// A joiner's leave is one datagram (0x24), which the original's client sends once and awaits no
/// answer to (`notes/network_transport.md` 7). Lost, its person is gone without a word, and the
/// host removes them as it removes any silent client; the others wait that long, then go on.
#[test]
fn a_leave_that_is_lost_ends_in_the_originals_removal() {
    if !data() {
        return;
    }
    let Some(started) = meet(&Table { people: 3, ..Table::default() }) else { return };
    let gone = [(300, Happening::LeaveUnheard(2))];
    let played = play(started, (13, length(900)), Trouble::default(), &gone);
    assert_eq!(played.playing, [0, 1], "{:?}", played.ticks);
    // The host calls it lag; the other joiner hears of a player lost, as after any boot.
    let reasons = [lockstep::wire::Removal::Lagging, lockstep::wire::Removal::Lost];
    for (at, reason) in reasons.into_iter().enumerate() {
        let removals: Vec<_> = played.notes[at]
            .iter()
            .filter_map(|n| match n {
                Note::Removed { reason, .. } => Some(*reason),
                _ => None,
            })
            .collect();
        assert_eq!(removals, [reason], "peer {at}: {:?}", played.notes[at]);
    }
    let after = played.removed_after.expect("removed");
    assert!((55_000..=59_500).contains(&after), "{after} ms");
}

/// What `notes` say of a lost host: `None` for each loss, and each one elected.
fn elected(notes: &[Note]) -> Vec<Option<u8>> {
    let told = notes.iter().filter_map(|n| match n {
        Note::HostSilent { left_ms: None } => Some(None),
        Note::Migrated { host, .. } => Some(Some(*host)),
        _ => None,
    });
    let told: Vec<_> = told.collect();
    assert!(told.len() <= notes.len(), "some of them");
    told
}

/// A joiner out of sync is voted out, and as with an original host nothing tells it so: the tick
/// that asks for the dump is the last it hears (lle:1005499e frees its slot before it queues the
/// 0x2b), so it counts the host's silence, as NeoEE 25 s, elects itself and plays on alone. The
/// host hears of the removal and plays on too.
#[test]
fn a_joiner_out_of_sync_hears_nothing_and_plays_on_alone() {
    if !data() {
        return;
    }
    let Some(started) = meet(&Table { people: 2, ..Table::default() }) else { return };
    let own = started[1].own;
    let gone = [(700, Happening::Stray(1))];
    let played = play(started, (61, length(2600)), Trouble::default(), &gone);
    let reason = lockstep::wire::Removal::OutOfSync;
    let told = Note::Removed { player: own, reason };
    assert_eq!(played.notes[0].iter().filter(|n| **n == told).count(), 1, "{:?}", played.notes[0]);
    let theirs = &played.notes[1];
    let warned = theirs.iter().filter_map(|n| match n {
        Note::HostSilent { left_ms } => *left_ms,
        _ => None,
    });
    assert_eq!(warned.collect::<Vec<_>>(), [20_000, 15_000, 10_000, 5_000], "{theirs:?}");
    assert_eq!(elected(theirs), [None, Some(own)], "{theirs:?}");
    let ended =
        |n: &Note| matches!(n, Note::Dropped(_) | Note::HostRemoved { .. } | Note::Ended(_));
    assert!(!theirs.iter().any(ended), "{theirs:?}");
    assert!(played.ticks[1] > 1200, "it plays on alone: {:?}", played.ticks);
}

/// The same with a third person, whom the one voted out elects first: they still play with the
/// host and never answer, so they are lost too, as the original's silence loses them, and the one
/// voted out goes on alone. The other two are told of the removal and stay in step.
#[test]
fn one_voted_out_of_three_ends_alone_and_the_two_play_on() {
    if !data() {
        return;
    }
    let Some(started) = meet(&Table { people: 3, ..Table::default() }) else { return };
    let (other, own) = (started[1].own, started[2].own);
    let gone = [(700, Happening::Stray(2))];
    let played = play(started, (62, length(4600)), Trouble::default(), &gone);
    assert_eq!(played.playing, [0, 1], "{:?}", played.ticks);
    let told = Note::Removed { player: own, reason: lockstep::wire::Removal::OutOfSync };
    for notes in &played.notes[..2] {
        assert_eq!(notes.iter().filter(|n| **n == told).count(), 1, "{notes:?}");
        assert_eq!(elected(notes), [], "their host stays: {notes:?}");
    }
    let theirs = &played.notes[2];
    assert_eq!(elected(theirs), [None, Some(other), None, Some(own)], "{theirs:?}");
    assert!(!theirs.iter().any(|n| matches!(n, Note::Ended(_))), "{theirs:?}");
}

/// A host out of sync is voted out by the two others, who stop at the tick that says so, elect the
/// first of them at once and play on together, every checksum of theirs agreeing.
#[test]
fn a_host_voted_out_of_three_leaves_the_two_in_step() {
    if !data() {
        return;
    }
    let Some(started) = meet(&Table { people: 3, ..Table::default() }) else { return };
    let (host, next) = (started[0].own, started[1].own);
    let gone = [(700, Happening::Stray(0))];
    let played = play(started, (63, length(2600)), Trouble::default(), &gone);
    assert!(played.playing.ends_with(&[1, 2]), "{:?}", played.playing);
    let told = Note::HostRemoved { player: host, out_of_sync: true };
    for notes in &played.notes[1..] {
        assert_eq!(notes.iter().filter(|n| **n == told).count(), 1, "{notes:?}");
        assert_eq!(elected(notes), [Some(next)], "at once, not by silence: {notes:?}");
        assert!(!notes.iter().any(|n| matches!(n, Note::Removed { .. })), "{notes:?}");
    }
    assert!(played.ticks[1] > 1200, "they play on: {:?}", played.ticks);
}

/// A guest whose machine dies in the room leaves its seat to somebody else, who joins, is ready
/// and plays.
#[test]
fn a_seat_left_in_the_room_is_taken_again() {
    if !data() {
        return;
    }
    let Ok(mut host) = LanSession::open_on(&here(), ("P0", SIZE), lan::Ports::ANY) else { return };
    (host.game_port, host.transfer_port) = (0, 0);
    host.host();
    let ports = host.ports;
    let mut all = vec![host];
    for name in ["P1", "P2"] {
        let mut joiner = LanSession::open_on(&here(), (name, SIZE), ports).expect("scripts");
        joiner.game_port = 0;
        all.push(joiner);
        frames(&mut all, 2000, &|s| !s[1].listed.is_empty());
        let games = all[1].parts.games.expect("the game list");
        all[1].build.tree.node_mut(games).props.selected = 0;
        all[1].join();
        frames(&mut all, 2000, &|s| tests::seated(&s[1]));
        assert!(tests::seated(&all[1]), "{name} seated: {:?}", all[1].chat);
        if name == "P1" {
            drop(all.pop());
            let empty = |s: &[LanSession]| s[0].room_state().is_some_and(|r| r.humans == 1);
            frames(&mut all, 2000, &empty);
            assert!(empty(&all), "the seat is open again");
        }
    }
    all[1].start_or_ready();
    frames(&mut all, 4000, &|s| ready(&s[0]) == 1);
    all[0].start_or_ready();
    frames(&mut all, 8000, &|s| s.iter().all(|s| s.started.is_some()));
    let started: Vec<_> = all.iter_mut().filter_map(LanSession::take_started).collect();
    assert_eq!(started.len(), 2, "both load: {:?}", all[0].chat);
    undisturbed(&play(started, (7, length(400)), Trouble::default(), &[]));
}

/// Two people: the host leaves, and the one left goes on playing against the computers, whose
/// orders still reach the world.
#[test]
fn the_last_person_plays_on_when_the_host_leaves() {
    if !data() {
        return;
    }
    let table = Table { people: 2, computers: 2, ..Table::default() };
    let Some(started) = meet(&table) else { return };
    let played = play(
        started,
        (2, length(900)),
        Trouble::default(),
        &[(300, Happening::Leave(0)), (600, Happening::Save)],
    );
    assert_eq!(played.playing, [1]);
    let notes = &played.notes[1];
    assert!(notes.iter().any(|n| matches!(n, Note::Save { .. })), "hosting now: {notes:?}");
}

/// Exit's statistics are made once the person has left the game over the network, as the
/// original's are (0065fb7c before 0065fa2f): they draw from the world's own generator, and a
/// peer still there answered with a world nobody else had, so whoever read their statistics was
/// out of sync, or everyone else was when that was the host (2026-12-22). No tick runs behind
/// them, and the presentation's clock stands: set back to the time played it ended the program
/// of whoever left a game faster than the default.
#[test]
fn the_statistics_wait_until_the_person_has_left() {
    if !data() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    let Some(mut started) = meet(&Table { people: 2, computers: 1, ..Table::default() }) else {
        return;
    };
    let started = started.pop().expect("the joiner");
    let own = started.own;
    let Machine { mut sim, .. } = Machine::of(&started);
    let mut world = sim.world().unwrap();
    let mut session = crate::session::Session::new();
    session.network = Some(crate::lan_peer(started, Some(&world)).unwrap());
    let mut selection = crate::select::Selection::new(own);
    selection.outbox = Some(Vec::new());
    // A game faster than the default: its ticks, 50 ms each on the presentation's clock, are
    // ahead of the time played.
    let (minute, shown) = (std::time::Duration::from_secs(60), 90_000);
    session.presentation.set_time(std::time::Duration::from_millis(shown));
    assert!(crate::presentation::leave_for_summary(&mut world, &mut selection, &mut session));
    assert!(session.record.is_some(), "the statistics");
    assert!(session.network.is_none() && selection.outbox.is_none(), "left first");
    let tick = world.tick();
    for _ in 0..2 {
        crate::triggers::advance(&mut world, (None, None), minute, (own, &mut session)).unwrap();
    }
    assert_eq!(world.tick(), tick, "nothing runs behind them");
    assert_eq!(session.presentation.now_ms(), shown, "nor does the presentation's clock");
}

/// A room nobody changes is a game to play, as the original's is: both people's halls train a
/// citizen, the epochs run to the last, and somebody can win. A room once opened with every
/// option at 0, which is a unit limit of nobody and a game without a winner (2026-12-20).
#[test]
fn a_room_left_as_it_opens_is_a_game_to_play() {
    if !data() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    let Some(started) = meet(&Table { people: 2, ..Table::default() }) else { return };
    let (Build::Random(a), Build::Random(b)) = (&started[0].build, &started[1].build) else {
        panic!("a random map")
    };
    assert_eq!(a, b, "the guest builds what the host does");
    eprintln!("the room as it opens: {a:?}");
    let orders = [(50, Happening::Train(0)), (100, Happening::Train(1))];
    // No other orders, so that nothing else takes the halls' food. An elephant of a neutral herd
    // may still stand in sight of a start and kill a citizen, as its script and the world's war
    // with every player say (0052e03d), so the dead count as well.
    let trouble = Trouble { quiet: Some(0), ..Trouble::default() };
    let played = play(started, (31, length(1_500)), trouble, &orders);
    undisturbed(&played);
    assert_eq!(played.trained.len(), 2, "both ordered one");
    let grew = played.trained.iter().all(|(before, after)| after > before);
    assert!(grew, "a citizen each: {:?}", played.trained);
}

/// Two games on one machine: what the other game's host writes to this one's guests, to a port
/// the system gave them after its own, changes nothing here.
#[test]
fn another_game_on_the_hosts_machine_is_not_heard() {
    if !data() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    let Some(started) = meet(&Table { people: 2, ..Table::default() }) else { return };
    let trouble = Trouble { neighbour: true, ..Trouble::default() };
    undisturbed(&play(started, (47, length(800)), trouble, &[]));
}

/// The room's fastest speed with the fastest units there are, ordered about by everyone: a plain
/// game, in which no unit may cross more than a tile in a tick and no peer may differ.
#[test]
fn the_fastest_units_at_the_fastest_speed_agree() {
    if !data() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    let options = vec![(room::SPEED, 3), (room::STARTING_EPOCH, 12)];
    let Some(started) = meet(&Table { people: 2, options, ..Table::default() }) else { return };
    let flying = Trouble { flying: true, ..Trouble::default() };
    undisturbed(&play(started, (41, length(1_500)), flying, &[]));
}

/// Every option of the room at its other values, one game each: what the room says is what every
/// peer builds.
#[test]
fn the_rooms_options_agree() {
    if !data() {
        return;
    }
    let tables: [&[(u8, i32)]; 4] = [
        &[(room::MAP_SIZE, 1), (room::MAP_TYPE, 1), (room::RESOURCES, 1), (room::REVEAL_MAP, 1)],
        &[(room::MAP_SIZE, 3), (room::MAP_TYPE, 3), (room::STARTING_EPOCH, 5), (room::SPEED, 2)],
        &[(room::VARIANT, 0), (room::DIFFICULTY, 2), (room::UNIT_LIMIT, 5), (room::WONDERS, 2)],
        &[
            (room::ENDING_EPOCH, 12),
            (room::CUSTOM_CIVILIZATIONS, 1),
            (room::LOCK_TEAMS, 1),
            (room::LOCK_SPEED, 1),
            (room::VICTORY, 0),
            (room::MAP_TYPE, 5),
        ],
    ];
    for (at, options) in tables.into_iter().enumerate() {
        let options = options.to_vec();
        let table = Table { people: 2, computers: 2, options, ..Table::default() };
        let Some(started) = meet(&table) else { return };
        let same = matches!((&started[0].build, &started[1].build),
            (Build::Random(a), Build::Random(b)) if a == b);
        assert!(same, "table {at}: {:?} {:?}", started[0].build, started[1].build);
        undisturbed(&play(started, (at as u64, length(400)), Trouble::default(), &[]));
    }
}

/// Two people fight two computer players at each difficulty of the room: every machine scales the
/// hits across that line alike (`FamilyDamageFactor_004d5f2c`, by the level `SetUpGame`
/// 0052e7c8 copies from the room's options), and every world agrees.
#[test]
fn people_fight_computers_at_each_difficulty() {
    if !data() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    for level in [0u8, 1, 2] {
        let options = vec![(room::DIFFICULTY, i32::from(level))];
        let table = Table { people: 2, computers: 2, options, ..Table::default() };
        let Some(started) = meet(&table) else { return };
        let clash = Trouble { clash: true, ..Trouble::default() };
        let played = play(started, (53, length(700)), clash, &[]);
        undisturbed(&played);
        eprintln!("difficulty {level}: dealt and taken {:?}", played.across);
        assert_eq!(played.levels, [level; 2], "the room's, on both machines");
        assert!(played.across.0 > 0 && played.across.1 > 0, "a fight: {:?}", played.across);
    }
}

/// Two people play a scenario, with its triggers and the computer players nobody sits on, the
/// joiner having fetched it from the host. Skipped, saying so, when no file seats two.
#[test]
fn two_people_play_a_scenario() {
    if !data() {
        eprintln!("SKIPPED: no game data under game/");
        return;
    }
    let Some(path) = tests::scenario_for(2) else { return };
    let table = Table { people: 2, scenario: Some(path), ..Table::default() };
    let Some(started) = meet(&table) else { return };
    assert_eq!(started[0].people, started[1].people, "one list of people");
    assert_eq!(started[0].people.count_ones(), 2, "both play");
    let pause = [(200, Happening::Pause(1))];
    let played = play(started, (2, length(800)), Trouble::default(), &pause);
    undisturbed(&played);
    // Once a communications tick, which is seven of the game's.
    assert!(played.compared >= length(800) / 7, "compared at {} ticks", played.compared);
}

/// Eight people play a scenario that seats them all, whoever else its file holds: a world of
/// every slot a file can fill, with nature beside them. Skipped, saying so, without one.
#[test]
fn eight_people_play_a_scenario() {
    if !data() {
        eprintln!("SKIPPED: no game data under game/");
        return;
    }
    let Some(path) = tests::scenario_for(8) else { return };
    let table = Table { people: 8, scenario: Some(path.clone()), ..Table::default() };
    let Some(started) = meet(&table) else { return };
    assert_eq!(started[0].people.count_ones(), 8, "everyone plays");
    let saved = [(300, Happening::Pause(5))];
    let played = play(started, (43, length(800)), Trouble::default(), &saved);
    eprintln!("{}: a world of {} players with nature", path.display(), played.slots);
    undisturbed(&played);
}

/// The ports of a game between machines: none of the original's, which a running game may hold.
const BETWEEN: lan::Ports = lan::Ports { broadcast: 28_585, lobby: 43_336 };
const BETWEEN_GAME: u16 = 43_334;
const BETWEEN_TRANSFER: u16 = 43_335;

/// A game played to its end: one after another gives up until one is left, who wins; everyone
/// sees the same winner, losers and statistics; and the same people then host, join and play
/// another, as they do when their games have gone back to the LAN screen.
#[test]
fn a_game_played_to_its_end_and_another_after_it() {
    if !data() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    let table = Table { people: 3, ..Table::default() };
    let Some(started) = meet(&table) else { return };
    let people: Vec<u8> = started.iter().map(|s| s.own).collect();
    let give_up = [(700, Happening::Resign(0)), (1_400, Happening::Resign(2))];
    let played = play(started, (21, length(2_100)), Trouble::default(), &give_up);
    undisturbed(&played);
    assert_eq!(played.playing, [0, 1, 2], "the beaten stay to watch");
    // Each machine makes its summary as its world shuts down (`EEWorld::Shutdown` 0052d64b calls
    // `FUN_0052f853`), which reports rows 13 and 14 again at that machine's game time
    // (0055dc0d): the report times are each machine's own, so they are left out.
    let lines = |summary: &game::score::Summary| -> Vec<_> {
        let agreed = |r: &game::score::Record| {
            let mut statistics = r.statistics;
            statistics.reported = [0; game::statistics::STATISTIC_COUNT];
            statistics
        };
        let of = |r: &game::score::Record| (r.player, r.result, r.score, agreed(r), r.human);
        summary.records().map(of).collect()
    };
    let shown = lines(&played.summaries[0]);
    for (at, summary) in played.summaries.iter().enumerate() {
        assert_eq!(lines(summary), shown, "peer {at}'s statistics");
        let mine = summary.records().find(|r| r.viewer).map(|r| (r.player, r.result));
        assert_eq!(mine, Some((people[at], if at == 1 { 1 } else { 2 })), "won or lost");
    }
    let Some(started) = meet(&table) else { panic!("the next game's room") };
    undisturbed(&play(started, (22, length(700)), Trouble::default(), &[]));
}

/// One frame of `session` and a little of the machine's time.
fn look(session: &mut LanSession) {
    session.frame(&[], SIZE);
    std::thread::sleep(std::time::Duration::from_millis(5));
}

/// This machine's side of a game between machines, started: the host waits for the other people
/// and starts once all are ready; the others go to the host's address and say Ready.
fn meet_between(host: bool, address: &str) -> Started {
    let people = usize::try_from(asked("EE_PARTY_PEOPLE", 2)).unwrap();
    assert!((2..=8).contains(&people), "a party");
    let name = format!("P{}", asked("EE_PARTY_SEAT", u32::from(!host)));
    let mut session = LanSession::open_on(&here(), (&name, SIZE), BETWEEN).expect("the lobby");
    (session.game_port, session.transfer_port) = (BETWEEN_GAME, BETWEEN_TRANSFER);
    session.downloads = std::env::temp_dir().join("party-between");
    let looks = 60_000;
    if host {
        session.host();
        assert!(matches!(session.network, Network::Hosting(_)), "hosting: {:?}", session.chat);
        let save = std::env::var("EE_PARTY_SAVE").ok().map(std::path::PathBuf::from);
        let table = match save {
            Some(save) => Table { people, save: Some(save), ..Table::default() },
            None => {
                let units = asked("EE_PARTY_UNITS", 500);
                let mut options = vec![(room::UNIT_LIMIT, room::unit_limit_index(units))];
                // The room's own entries for the epoch and the difficulty, when asked for.
                let wanted = [
                    ("EE_PARTY_EPOCH", room::STARTING_EPOCH),
                    ("EE_PARTY_DIFFICULTY", room::DIFFICULTY),
                ];
                for (name, option) in wanted {
                    let entry = asked(name, u32::MAX);
                    options.extend(i32::try_from(entry).ok().map(|entry| (option, entry)));
                }
                let computers = usize::try_from(asked("EE_PARTY_COMPUTERS", 2)).unwrap();
                assert!(people + computers <= 8, "the room's rows");
                Table { people, computers, options, ..Table::default() }
            }
        };
        // The room's controls hold nothing to choose before the first frames, and a choice made
        // then is lost without a word.
        (0..20).for_each(|_| look(&mut session));
        set_room(&mut session, &table);
        for (option, value) in &table.options {
            let set = session.room_state().map(|r| r.option(*option));
            eprintln!("OPTION {option} entry {value}: {set:?}");
        }
        (0..looks).any(|_| {
            look(&mut session);
            ready(&session) == people - 1
        });
        assert_eq!(ready(&session), people - 1, "the others came: {:?}", session.chat);
        session.start_or_ready();
    } else {
        let address: std::net::IpAddr = address.parse().expect("the host's address");
        let lobby = SocketAddr::new(address, BETWEEN.lobby);
        // The host may open its room later than this side looks for it.
        let network = (0..300).find_map(|_| {
            let network = session.connect(lobby, "").ok();
            network.is_none().then(|| std::thread::sleep(std::time::Duration::from_secs(1)));
            network
        });
        session.network = network.expect("the host's room");
        let may = |s: &LanSession| s.room_state().is_some_and(|r| r.may_be_ready());
        (0..looks).any(|_| {
            look(&mut session);
            tests::seated(&session) && may(&session)
        });
        assert!(tests::seated(&session), "seated: {:?}", session.chat);
        session.start_or_ready();
    }
    (0..looks).any(|_| {
        look(&mut session);
        session.started.is_some()
    });
    session.take_started().unwrap_or_else(|| panic!("started: {:?}", session.chat))
}

/// How many living units each player has, nature first: computer players that play train more.
fn units_of(world: &World<'_>) -> Vec<usize> {
    let alive = |p: u8| world.units().iter().filter(|u| u.alive && u.owner == p).count();
    let counts: Vec<usize> = (0..world.player_count()).map(alive).collect();
    assert!(counts.len() > 1, "somebody plays");
    counts
}

/// The settings this machine builds from are the ones its variables name, as the host chose them
/// in its room: a room that let a choice fall would play another, easier game.
fn in_force(settings: &crate::setup::Settings) {
    let computer = |s: &&crate::setup::Slot| s.kind == crate::setup::Kind::Computer;
    let computers = u32::try_from(settings.slots.iter().filter(computer).count()).unwrap();
    assert_eq!(computers, asked("EE_PARTY_COMPUTERS", 2), "the computer players");
    assert_eq!(settings.population_limit, asked("EE_PARTY_UNITS", 500), "the unit limit");
    let epoch = u32::from(settings.epoch_start);
    assert_eq!(epoch, asked("EE_PARTY_EPOCH", epoch), "the starting epoch");
    let difficulty = u32::from(settings.difficulty);
    assert_eq!(difficulty, asked("EE_PARTY_DIFFICULTY", difficulty), "the difficulty");
    eprintln!("IN FORCE epoch {epoch} difficulty {difficulty} computers {computers}");
}

/// One machine's side of a game between several, over the real network, `EE_PARTY_PEOPLE` of
/// them (two) with this one named for `EE_PARTY_SEAT` (one): `EE_PARTY_SIDE` is `host`
/// or the host's address, and nothing runs without it. The host's vote compares every checksum
/// of them all (the original's own check), so a difference ends in somebody's removal; each side
/// also prints its checksum every thousand ticks or so, to set beside the other's. The clock
/// runs ten times as fast as the machine's once both play. `EE_PARTY_SLOW` makes this side's
/// world take that many seconds longer to build, and `EE_PARTY_PACE` is another pace than ten.
/// Halfway both save, and the host's `EE_PARTY_SAVE` resumes such a file instead of a new game,
/// for `EE_PARTY_TICKS` in all.
#[test]
fn one_side_of_a_game_between_machines() {
    let Ok(side) = std::env::var("EE_PARTY_SIDE") else {
        eprintln!("SKIPPED: no EE_PARTY_SIDE (host, or the host's address)");
        return;
    };
    let host = side == "host";
    let started = meet_between(host, &side);
    eprintln!("BUILD {:?}", started.build);
    if let Build::Random(settings) = &started.build {
        in_force(settings);
    }
    let ticks = length(2000);
    let own = started.own;
    let table = started.table.clone();
    let Machine { options, mut sim, data, mut script } = Machine::of(&started);
    // As in the app, a thread serves the network while the world builds (`won::progress`).
    let serving = crate::won::progress::Serving::start(started).unwrap();
    let slow = u64::from(asked("EE_PARTY_SLOW", 0));
    let leaves = if host { asked("EE_PARTY_LEAVE", u32::MAX) } else { u32::MAX };
    std::thread::sleep(std::time::Duration::from_secs(slow));
    let pace = u64::from(asked("EE_PARTY_PACE", 10));
    assert!((1..=10).contains(&pace), "a pace");
    let setup = crate::computer_setup(&sim);
    let mut world = sim.world().unwrap();
    crate::resume_table(&options, Some(&mut world)).unwrap();
    let (from, mut asked) = (world.tick(), false);
    eprintln!("UNITS at the start, by player: {:?}", units_of(&world));
    let beside = (Some(&mut *world), data.as_ref(), Some(setup));
    let (mut computers, mut running) =
        crate::scenario_players(beside, script.as_mut(), &options).unwrap();
    let mut peer = crate::lan_peer(serving.finish().unwrap(), Some(&world)).unwrap();
    let (mut state, mut notes) = (u64::from(own), Vec::new());
    let start = std::time::Instant::now();
    let (mut last, mut now, mut printed, mut moved) = (0, 0, 0, start);
    while world.tick() < ticks && !peer.over && moved.elapsed().as_secs() < 120 {
        let real = u64::try_from(start.elapsed().as_millis()).unwrap();
        // The other side may still be loading at first: the machine's own pace until both play.
        let pace = if world.tick() < from + 700 { 1 } else { pace };
        let passed = u32::try_from((real - last) * pace).unwrap().min(500);
        (last, now) = (real, now + u64::from(passed));
        peer.playing().pass(passed, false);
        let chosen = (draw(&mut state, 40) == 0).then(|| order(&world, own, &mut state));
        let actions: Vec<Action> = chosen.flatten().into_iter().collect();
        let mut scenario = lockstep::Scenario {
            computers: computers.as_mut(),
            triggers: running.as_mut().map(|r| &mut r.triggers),
            events: None,
        };
        let before = world.tick();
        let told = peer.step(now, (&mut world, &mut scenario), (&actions, &[]));
        if world.tick() >= leaves {
            // As a person's Quit: the peer is dropped, and runs on the machine's own clock while
            // it waits for the answers. The told clock stands still with nobody to move it.
            peer.playing().set_weather(None);
            drop(peer);
            eprintln!(
                "LEFT {} in {} ms",
                world.tick(),
                start.elapsed().as_millis() - u128::from(real)
            );
            return;
        }
        if peer.runs_server() && !asked && world.tick() >= u32::midpoint(from, ticks) {
            asked = peer.request_save("between.ees", Asked::Screen);
        }
        for note in &told {
            if let (Note::Save { name, .. }, Some(table)) = (note, &table) {
                let file = resume::write(&world, table, (99, usize::from(own)), name);
                eprintln!("SAVED {} {}", world.tick(), file.display());
            }
        }
        notes.extend(told.into_iter().filter(|n| !matches!(n, Note::Lag { .. })));
        if world.tick() != before {
            moved = std::time::Instant::now();
        }
        // The other side prints the same ticks, though its frames fall otherwise.
        if world.tick() != before && world.tick() >= printed {
            let counters = OriginalCounters::default();
            eprintln!("TICK {} {:08x}", world.tick(), world.original_checksum(counters));
            let round = world.tick() / 700 * 700;
            printed = if world.tick() < round + 8 { world.tick() + 1 } else { round + 700 };
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let (agreed, checksummed) = peer.original_counts();
    eprintln!("UNITS at the end, by player: {:?}", units_of(&world));
    eprintln!("ENDED {} agreed {agreed} checksummed {checksummed} {notes:?}", world.tick());
    assert!(world.tick() >= ticks, "stopped at {}: {notes:?}", world.tick());
    assert!(!host || agreed + 2 >= checksummed, "agreed {agreed} of {checksummed}");
}
