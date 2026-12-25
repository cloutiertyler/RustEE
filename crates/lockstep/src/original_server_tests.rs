//! The host (`original_server`) against the port's own client of an original host
//! (`original_guest`), in memory: joins, the start, ticks with everyone's orders and agreeing
//! checksums, a vote on a client out of sync, pauses, a leave, a drop, refusals and a
//! migrated host's resume. Each peer runs a stand-in world whose checksum sums the seed, the
//! start's draw, the physics ticks and the inputs it executed, so any tick run differently on
//! one peer shows.

extern crate std;

use crate::fuzz::{Rng, mutate};
use crate::original_engine::{self as engine, EVERYONE, Engine, FROM_HOST, Route};
use crate::original_game;
use crate::original_guest::{self as guest, Guest};
use crate::original_join;
use crate::original_lobby::{self as lobby, GameOptions, PlayerInformation};
use crate::original_migration::{self as migration, Outcome, Seat};
use crate::original_server::{
    CHECKSUM_FIRST, CLIENT_SLOTS, Config, Heard, Outbox, Phase, Removal, SEND_INTERVAL_MS, Server,
    To,
};
use crate::original_server_game::slot_bit;
use std::boxed::Box;
use std::vec::Vec;

const VERSION: &[u8] = b"v2.00.3750";
const CONTENT: u32 = 0x140f_4ea6;
const NAMES: [&[u8]; 4] = [b"Host", b"Alice", b"Bob", b"Carol"];
const SEED: u32 = 77;
/// StopActiveGroup (0x8a), five bytes: a fixed-size order.
const STOP: [u8; 5] = [0, 0x8a, EVERYONE, 0, 0];

const OPTIONS: GameOptions<'static> = GameOptions {
    custom_civilizations: 0,
    unapplied: 0,
    cheats: 0,
    difficulty: 1,
    ending_epoch: 14,
    speed: 0,
    game_type: lobby::GAME_SCENARIO,
    variant: 1,
    lock_speed: 1,
    lock_teams: 0,
    map_size: 0,
    record: 0,
    resources: 0,
    reveal: 0,
    starting_epoch: 0,
    unit_limit: 200,
    victory: 1,
    wonders: 0,
    map: b"probe.scn",
};

/// The room's hand-over for `people` humans in blocks 0 up (the host's first), the rest
/// closed, as `Room::player_block` makes them.
fn blocks(people: usize) -> [PlayerInformation<'static>; 16] {
    core::array::from_fn(|index| {
        let human = index < people;
        PlayerInformation {
            index: u32::try_from(index).unwrap(),
            kind: if human { lobby::BLOCK_HUMAN } else { lobby::BLOCK_CLOSED },
            saved_kind: lobby::BLOCK_OPEN,
            name: if human { NAMES[index] } else { b"" },
            unread: 0,
            colour: u32::try_from(index).unwrap(),
            team: 0,
            citizens: 5,
            ready: u8::from(index == 0),
            local: 0,
            last: u8::from(!human),
        }
    })
}

fn config(people: usize) -> Config<'static> {
    Config {
        options: OPTIONS,
        blocks: blocks(people),
        seed: SEED,
        host_address: b"10.0.0.1",
        version: VERSION,
        content: CONTENT,
        rate: 20,
        grant: 7,
        interval_ms: SEND_INTERVAL_MS,
        first_number: 5,
    }
}

/// A stand-in world.
#[derive(Default, Clone, Copy, Debug)]
struct Stand {
    draws: u32,
    ticks: u32,
    inputs: u32,
    removed: u32,
}

impl Stand {
    fn checksum(&self) -> u32 {
        SEED + 1000 * self.draws + self.ticks + 100_000 * self.inputs
    }

    /// Runs a tick's inputs for everyone, then its physics ticks.
    fn run(&mut self, count: u8, mut inputs: &[u8], ticks: u8) {
        for _ in 0..count {
            // Only a damaged tick stops short, and the rest of it is left, as the feed leaves it.
            let Ok((message, rest)) = original_game::next(inputs) else { break };
            inputs = rest;
            if message[2] != EVERYONE {
                continue;
            }
            if message[1] == original_game::ENGINE_REMOVE_PLAYER {
                self.removed += 1;
            } else {
                self.inputs += 1;
            }
        }
        self.ticks += u32::from(ticks);
    }
}

/// What a guest heard that a test looks at.
#[derive(Clone, Copy, Debug, Default)]
struct Noted {
    removed: Option<(u8, bool, bool)>,
    paused: Option<bool>,
    left: bool,
}

/// The host, its clients and the datagrams between them.
struct Net {
    server: Box<Server<'static>>,
    guests: Vec<Guest<'static>>,
    host: Stand,
    stands: Vec<Stand>,
    to_server: Vec<(u32, Vec<u8>)>,
    to_guests: Vec<(u32, Vec<u8>)>,
    /// Peers cut off both ways.
    deaf: Vec<u32>,
    /// A guest whose checksums are off by one.
    liar: Option<usize>,
    /// The guests' 0x5e datagrams still to lose on the way to the host.
    lose_loaded: u32,
    /// A guest that leaves when asked to load instead of loading.
    quits_loading: Option<usize>,
    /// The 0x5e datagrams the host was sent.
    loaded_sent: u32,
    /// The guests the host marks as unable to host as they join, a bit each.
    marked: u32,
    /// The host queues a client's 0x6a for everyone, as the original's does (004c3b92).
    original_host: bool,
    /// The host's own 0x6a has its flag set, as NeoEE's has in about half its games.
    host_flagged: bool,
    /// The 0x6a's the clients sent.
    marks_sent: u32,
    /// Damages one datagram in twenty on its way, and refusals are then expected.
    noise: Option<Rng>,
    heard: Vec<Heard>,
    /// Every datagram the host sent.
    sent: Vec<Vec<u8>>,
    noted: Vec<(u32, Noted)>,
    /// Every checksum reported for a tick, by tick: the host's first.
    checksums: Vec<(u32, u32)>,
}

impl Net {
    fn new(people: usize) -> Net {
        let guests = (1..people)
            .map(|at| {
                Guest::new(guest::Config {
                    name: NAMES[at],
                    version: VERSION,
                    content: CONTENT,
                    behind_firewall: false,
                    attempts: 10,
                    neoee: false,
                })
            })
            .collect();
        Net {
            server: Box::new(Server::new(config(people))),
            guests,
            host: Stand::default(),
            stands: std::vec![Stand::default(); people - 1],
            to_server: Vec::new(),
            to_guests: Vec::new(),
            deaf: Vec::new(),
            liar: None,
            lose_loaded: 0,
            quits_loading: None,
            loaded_sent: 0,
            marked: 0,
            original_host: false,
            host_flagged: false,
            marks_sent: 0,
            noise: None,
            heard: Vec::new(),
            sent: Vec::new(),
            noted: Vec::new(),
            checksums: Vec::new(),
        }
    }

    fn server_sent(&mut self, out: &Outbox) {
        for (to, bytes) in out.iter() {
            self.sent.push(bytes.to_vec());
            let peers: Vec<u32> = match to {
                To::Peer(peer) => std::vec![peer],
                To::Slots(mask) => (1..=CLIENT_SLOTS)
                    .filter(|s| mask & slot_bit(*s) != 0)
                    .filter_map(|s| self.server.peer(s))
                    .collect(),
            };
            for peer in peers.into_iter().filter(|p| !self.deaf.contains(p)) {
                self.to_guests.push((peer, bytes.to_vec()));
            }
        }
    }

    fn guest_sent(&mut self, peer: u32, out: &guest::Outbox) {
        if self.deaf.contains(&peer) {
            return;
        }
        for bytes in out.iter() {
            if bytes[1] == lobby::START_LOADING_RESPONSE {
                self.loaded_sent += 1;
                if self.lose_loaded > 0 {
                    self.lose_loaded -= 1;
                    continue;
                }
            }
            self.to_server.push((peer, bytes.to_vec()));
        }
    }

    /// The host runs its ticks and reports its checksums.
    fn host_heard(&mut self, heard: Heard) {
        if heard.start {
            self.host.draws += 1;
        }
        if let Some(tick) = heard.tick {
            if tick.checksum {
                let value = self.host.checksum();
                self.checksums.push((tick.number, value));
                let vote = self.server.checksummed(tick.number, value);
                self.heard.push(vote);
            }
            self.host.run(tick.count, tick.inputs(), tick.ticks);
        }
        self.heard.push(heard);
    }

    /// A guest loads, draws, checksums and runs as it is asked.
    fn guest_ran(&mut self, at: usize, heard: &guest::Heard<'_>, out: &mut guest::Outbox) {
        if let Some((_, seed)) = heard.load {
            assert!(seed == SEED || self.noise.is_some(), "the host's seed");
            let Some((_, block)) = self.guests[at].seat() else { return };
            let player = (block % 16) + 1;
            if self.quits_loading == Some(at) {
                self.guests[at].leave(out);
                return;
            }
            self.guests[at].loaded(player, out);
        }
        let stand = &mut self.stands[at];
        if heard.start {
            stand.draws += 1;
        }
        if let Some(tick) = heard.tick {
            if tick.checksum {
                let value = stand.checksum() + u32::from(self.liar == Some(at));
                self.checksums.push((tick.number, value));
                self.guests[at].checksummed(tick.number, value, out);
            }
            stand.run(tick.count, tick.inputs, tick.ticks);
        }
    }

    fn deliver(&mut self) {
        for (peer, bytes) in core::mem::take(&mut self.to_server) {
            let mut out = Outbox::default();
            let bytes = self.damaged(bytes);
            if self.original_host && bytes[1] == lobby::PLAYER_SLOT {
                assert!(self.server.phase() < Phase::Starting, "before the start is asked for");
                self.server.enqueue_input(&bytes);
                self.marks_sent += 1;
                continue;
            }
            let heard = self.server.receive(peer, &bytes, b"10.0.0.9", &mut out);
            assert!(heard.is_ok() || self.noise.is_some(), "{heard:?}");
            self.server_sent(&out);
            if let Ok(heard) = heard {
                let joined = heard.joined.filter(|(peer, ..)| self.marked & 1 << peer != 0);
                assert!(joined.is_none_or(|(_, slot, _)| self.server.pass_over(slot)), "early");
                self.host_heard(heard);
            }
        }
        for (peer, bytes) in core::mem::take(&mut self.to_guests) {
            let at = usize::try_from(peer).unwrap();
            let mut out = guest::Outbox::default();
            let mut bytes = self.damaged(bytes);
            let own = [0x6a, EVERYONE, FROM_HOST, 0, 1, FROM_HOST];
            let own_at = bytes.windows(own.len()).position(|w| w == own);
            if let Some(at) = own_at.filter(|_| self.host_flagged) {
                bytes[at + own.len()] = 1;
            }
            let heard = match self.guests[at].receive(&bytes, &mut out) {
                Ok(heard) => heard,
                Err(error) => {
                    assert!(self.noise.is_some(), "{error:?}");
                    self.guest_sent(peer, &out);
                    continue;
                }
            };
            let mut answers = guest::Outbox::default();
            self.guest_ran(at, &heard, &mut answers);
            let noted = Noted {
                removed: heard.removed.iter().next(),
                paused: heard.paused,
                left: heard.left,
            };
            self.noted.push((peer, noted));
            self.guest_sent(peer, &out);
            self.guest_sent(peer, &answers);
        }
    }

    /// `bytes` as they arrive: whole, or now and then damaged when there is noise.
    fn damaged(&mut self, bytes: Vec<u8>) -> Vec<u8> {
        let Some(draws) = &mut self.noise else { return bytes };
        if draws.below(20) == 0 { mutate(draws, &bytes) } else { bytes }
    }

    /// One 50 ms step: every datagram delivered, then time for everyone; the host starts
    /// loading once everyone has joined.
    fn step(&mut self) {
        for _ in 0..64 {
            if self.to_server.is_empty() && self.to_guests.is_empty() {
                break;
            }
            self.deliver();
        }
        let mut out = Outbox::default();
        let heard = self.server.elapse(50, &mut out);
        self.server_sent(&out);
        self.host_heard(heard);
        for at in 0..self.guests.len() {
            let mut out = guest::Outbox::default();
            self.guests[at].elapse(50, &mut out);
            self.guest_sent(u32::try_from(at).unwrap(), &out);
        }
        if self.server.phase() == Phase::Joining && self.server.everyone_joined() {
            self.server.start_loading();
            let mut heard = Heard::default();
            self.server.loaded(1, &mut heard);
            self.host_heard(heard);
        }
    }

    fn run_until(&mut self, steps: u32, done: &dyn Fn(&Net) -> bool) {
        for _ in 0..steps {
            if done(self) {
                return;
            }
            self.step();
        }
        assert!(done(self), "not reached in {steps} steps: {:?}", self.server.phase());
    }

    fn running(&self) -> bool {
        self.server.phase() == Phase::Running && self.host.ticks > 0
    }

    /// Every tick's reported checksums, grouped: each tick's values agree.
    fn agreed(&self) -> u32 {
        let mut ticks = 0;
        for (number, value) in &self.checksums {
            let same = self.checksums.iter().filter(|(n, _)| n == number);
            assert!(same.clone().all(|(_, v)| v == value), "tick {number} disagrees");
            ticks += u32::from(same.count() == self.guests.len() + 1);
        }
        ticks
    }

    fn removed(&self) -> Vec<Removal> {
        self.heard.iter().filter_map(|h| h.removed).collect()
    }
}

/// Two originals join the host by name: each gets a slot and its block, loads as the world
/// player its block makes it, the host sends every player's slot and the start, and the game
/// runs: every peer ran the same ticks and drew once, and from tick 40 every checksum agrees.
#[test]
fn two_clients_join_load_and_play_in_step() {
    let mut net = Net::new(3);
    net.run_until(400, &|n| n.running());
    let joined: Vec<(u32, u8, u8)> = net.heard.iter().filter_map(|h| h.joined).collect();
    assert_eq!(joined.len(), 2, "two joins");
    for (peer, slot, block) in joined {
        assert_eq!(u32::from(block), peer + 1, "matched to its block by name");
        assert_eq!(net.server.player_of(slot), Some(block + 1), "loaded as its block's player");
    }
    net.run_until(2000, &|n| n.agreed() >= 10);
    assert!(net.checksums.iter().all(|(n, _)| *n >= CHECKSUM_FIRST), "from tick 40");
    for stand in &net.stands {
        assert_eq!(stand.draws, 1, "one start");
        let behind = net.host.ticks - stand.ticks;
        assert!(behind <= 7, "at most the tick in flight: {behind}");
    }
    assert!(net.removed().is_empty(), "nobody removed");
}

/// Each client's first 0x5e is lost on the way (the PC's loopback drops datagrams): each says
/// it loaded again a second later (`guest::LOADED_RESEND_MS`), the host counts each client once
/// and starts, every checksum agrees, and once the host's 0x97 is in nobody says it again.
#[test]
fn a_lost_loaded_message_is_said_again() {
    let mut net = Net::new(3);
    net.lose_loaded = 2;
    net.run_until(400, &|n| n.running());
    assert_eq!(net.lose_loaded, 0, "both first 0x5e were lost");
    assert_eq!(net.loaded_sent, 4, "each client said it twice: {}", net.loaded_sent);
    net.run_until(2000, &|n| n.agreed() >= 10);
    assert_eq!(net.loaded_sent, 4, "and never again once the game screen came");
    for stand in &net.stands {
        assert_eq!(stand.draws, 1, "one start");
    }
    assert!(net.removed().is_empty(), "nobody removed");
}

/// A client that leaves while the others load no longer holds the start back: the host counts
/// it as loaded (`EEServer::RemovePlayer_004c2ff7`), and the other two play in step.
#[test]
fn a_client_gone_while_loading_holds_nobody_back() {
    let mut net = Net::new(3);
    net.quits_loading = Some(1);
    net.run_until(400, &|n| n.running());
    assert_eq!(net.removed().len(), 1, "the leaver removed");
    let stand = net.stands[0];
    net.run_until(2000, &|n| n.stands[0].ticks > stand.ticks + 100);
    assert_eq!(net.stands[0].draws, 1, "the one left started once");
    assert_eq!(net.stands[1].draws, 0, "the leaver never started");
}

/// The host's only client leaves while loading: the host goes on to the game screen and its
/// game, but sends no player's slot (`EEServer::SendPlayerSlotInfos_004c483a` sends them only
/// while more than one of those loading remains), so its own seat is not set; with the client
/// there, both seats are.
#[test]
fn the_host_alone_after_loading_sends_no_slots() {
    let mut net = Net::new(2);
    net.quits_loading = Some(0);
    net.run_until(400, &|n| n.running());
    assert_eq!(net.removed().len(), 1, "the leaver removed");
    let own = usize::from(net.server.own_player);
    assert!(own >= 1, "the host loaded");
    assert!(net.server.seats.iter().all(|s| !s.human), "no slot sent, none seated");
    let mut both = Net::new(2);
    both.run_until(400, &|n| n.running());
    assert_eq!(both.server.seats.iter().filter(|s| s.human).count(), 2, "both seated");
}

/// Orders from a client (as a datagram of its own) and from the host go into the next tick for
/// everyone, each from the slot it came from, and every peer runs them at the same tick.
#[test]
fn orders_reach_every_peer_in_the_same_tick() {
    let mut net = Net::new(3);
    net.run_until(400, &|n| n.running());
    let mut out = guest::Outbox::default();
    net.guests[0].input(&STOP, &mut out).unwrap();
    net.guest_sent(0, &out);
    net.server.input(&STOP).unwrap();
    net.run_until(200, &|n| n.host.inputs == 2 && n.stands.iter().all(|s| s.inputs == 2));
    net.run_until(2000, &|n| n.agreed() >= 5);
    assert!(net.removed().is_empty(), "nobody removed");
}

/// The host's own input for itself alone (a civilization request, 0x7e to 0xfe) keeps its
/// addressee in the tick, so no peer counts it among the inputs for everyone.
#[test]
fn the_hosts_input_for_itself_is_for_no_one_else() {
    let mut net = Net::new(2);
    net.run_until(400, &|n| n.running());
    let mut own = STOP;
    own[2] = FROM_HOST;
    net.server.input(&own).unwrap();
    net.server.input(&STOP).unwrap();
    net.run_until(200, &|n| n.host.inputs == 1 && n.stands[0].inputs == 1);
    net.run_until(2000, &|n| n.agreed() >= 5);
    assert_eq!((net.host.inputs, net.stands[0].inputs), (1, 1), "the second alone");
}

/// A client whose checksum differs from the other two is marked by the vote: the next tick
/// asks for the dump and grants nothing, and its removal (booted, out of sync, its world
/// player) goes to everyone; the others play on.
#[test]
fn the_vote_removes_the_client_out_of_sync() {
    let mut net = Net::new(3);
    net.liar = Some(1);
    net.run_until(3000, &|n| !n.removed().is_empty());
    let vote = net.heard.iter().find_map(|h| h.vote).expect("a vote");
    assert_eq!(vote.out_of_sync, slot_bit(2), "the liar's slot");
    let removal = net.removed()[0];
    let expected = Removal { slot: 2, out_of_sync: true, exiting: false, booted: true };
    assert_eq!(removal, expected);
    assert_eq!(net.server.peer(2), None, "out of the game");
    net.run_until(200, &|n| n.stands[0].removed == 1 && n.host.removed == 1);
    let told = net.noted.iter().find_map(|(p, n)| n.removed.filter(|_| *p == 0));
    let player = net.server.player_of(2);
    assert_eq!(player, None, "gone from the server");
    assert_eq!(
        told,
        Some((3, true, false)),
        "the 0x2b names world player 3, out of sync, not exiting"
    );
    let before = net.host.ticks;
    net.run_until(400, &|n| n.host.ticks > before + 70);
}

/// A host voted out of sync by its two clients is stopped at the tick that says so: neither
/// answers it, so no later tick goes out, and one that comes all the same is neither run nor
/// answered. Both clients stand at the same tick, from which the next host goes on. (An original
/// host's further ticks parted two port players, 2026-12-22.)
#[test]
fn a_host_voted_out_sends_nobody_another_tick() {
    let mut net = Net::new(3);
    net.run_until(600, &|n| n.running());
    net.host.draws += 1;
    net.run_until(3000, &|n| n.stands.iter().all(|s| s.removed == 1));
    let told = net.noted.iter().filter(|(_, n)| n.removed == Some((FROM_HOST, true, false)));
    assert_eq!(told.count(), 2, "each hears that the host is out of sync, once");
    assert!(net.server.told_gone(), "their checksums say that they have it");
    let last = net.stands[0].ticks;
    for _ in 0..60 {
        net.step();
    }
    let stray = Engine::Tick {
        number: net.server.next_number,
        ticks: 15,
        unread: 20,
        checksum: true,
        dump: false,
        count: 0,
        messages: &[],
    };
    let mut bytes = [0u8; 32];
    let route = Route { for_slot: EVERYONE, from_slot: FROM_HOST };
    let length = engine::encode(route, &stray, &mut bytes).unwrap() as usize;
    for guest in &mut net.guests {
        let mut out = guest::Outbox::default();
        let heard = guest.receive(&bytes[..length], &mut out).unwrap();
        assert!(heard.tick.is_none(), "not run");
        assert_eq!(out.iter().count(), 0, "nor answered");
    }
    assert_eq!([net.stands[0].ticks, net.stands[1].ticks], [last, last], "on the same tick");
}

/// With two players a disagreement marks the client, never the host.
#[test]
fn with_two_players_the_client_is_out_of_sync() {
    let mut net = Net::new(2);
    net.liar = Some(0);
    net.run_until(3000, &|n| !n.removed().is_empty());
    assert_eq!(net.removed()[0].slot, 1, "the client");
}

/// A pause goes to everyone with the tick's number and takes effect when all have answered;
/// paused ticks grant nothing; the unpause runs the game again.
#[test]
fn a_pause_waits_for_everyone_then_holds_the_game() {
    let mut net = Net::new(3);
    net.run_until(400, &|n| n.running());
    net.server.pause();
    net.run_until(200, &|n| n.server.phase() == Phase::Paused);
    assert!(net.heard.iter().any(|h| h.paused == Some(true)), "reported");
    let answered = net.noted.iter().filter(|(_, n)| n.paused == Some(true)).count();
    assert_eq!(answered, 2, "both clients paused");
    let held = net.host.ticks;
    for _ in 0..200 {
        net.step();
    }
    assert_eq!(net.host.ticks, held, "no physics while paused");
    net.server.unpause();
    net.run_until(400, &|n| n.server.phase() == Phase::Running && n.host.ticks > held);
    assert!(net.removed().is_empty(), "nobody removed");
}

/// A client that leaves gets no answer (no 0x25: `Server::left`) and the others its removal
/// (exiting, not booted); a client that goes silent is booted after the lag rounds; the host plays on alone.
#[test]
fn leaving_and_dropping_remove_players() {
    let mut net = Net::new(4);
    net.run_until(500, &|n| n.running());
    let mut out = guest::Outbox::default();
    net.guests[0].leave(&mut out);
    net.guest_sent(0, &out);
    net.run_until(100, &|n| !n.removed().is_empty());
    let left = net.removed()[0];
    assert_eq!(left, Removal { slot: 1, out_of_sync: false, exiting: true, booted: false });
    assert!(!net.noted.iter().any(|(p, n)| *p == 0 && n.left), "no 0x25");
    net.deaf.push(2);
    net.run_until(4000, &|n| n.removed().len() == 2);
    let dropped = net.removed()[1];
    assert_eq!(dropped, Removal { slot: 3, out_of_sync: false, exiting: false, booted: true });
    let before = net.host.ticks;
    net.run_until(400, &|n| n.host.ticks > before + 70 && n.stands[1].ticks > before);
}

/// Whoever left before the host is lost is neither elected nor waited for (`PlayerLeft` 00530bf8
/// takes their slot): the first client of three leaves, or is booted, then the host is lost; both
/// others choose the second, which waits for the third alone.
#[test]
fn one_who_left_is_not_elected() {
    for booted in [false, true] {
        let mut net = Net::new(4);
        net.run_until(500, &|n| n.running());
        if booted {
            net.deaf.push(0);
        } else {
            let mut out = guest::Outbox::default();
            net.guests[0].leave(&mut out);
            net.guest_sent(0, &out);
        }
        net.run_until(4000, &|n| !n.removed().is_empty());
        assert_eq!(net.removed()[0].booted, booted, "how the first went");
        let before = net.host.ticks;
        net.run_until(400, &|n| n.stands[1].ticks > before && n.stands[2].ticks > before);
        for (at, wanted) in
            [(1usize, Outcome::Host { reconnects: 1 }), (2, Outcome::Join { player: 3 })]
        {
            assert_eq!(net.guests[at].elect(&|_| false), Some(wanted), "booted: {booted}");
        }
    }
}

/// The host refuses in the original's order: a wrong version (4), other data (8), and a name
/// no human block has (3); after the start, a join is too late (0x2751).
#[test]
fn refusals_follow_the_original_order() {
    let mut server = Box::new(Server::new(config(2)));
    let request = |version: &[u8], content: u32, player: &[u8]| {
        let request =
            Engine::ConnectionRequest { behind_firewall: false, version, player, content };
        let mut bytes = [0u8; 128];
        let route = Route { for_slot: EVERYONE, from_slot: EVERYONE };
        let length = engine::encode(route, &request, &mut bytes).unwrap() as usize;
        bytes[..length].to_vec()
    };
    let cases: [(&[u8], u32, &[u8], i32); 3] = [
        (b"v2.00.6345", CONTENT, b"Alice", original_join::WRONG_VERSION),
        (VERSION, 0x140c_98c9, b"Alice", original_join::DIFFERENT_DATA),
        (VERSION, CONTENT, b"Mallory", original_join::NO_ROOM),
    ];
    for (peer, (version, content, name, result)) in (0u32..).zip(cases) {
        let mut out = Outbox::default();
        let heard = server.receive(peer, &request(version, content, name), b"", &mut out).unwrap();
        assert_eq!(heard.refused, Some((peer, result)), "{result}");
        let (to, bytes) = out.iter().next().unwrap();
        assert_eq!(to, To::Peer(peer), "to the asker alone");
        let (_, response) = engine::decode(bytes).unwrap();
        assert!(matches!(response, Engine::ConnectionResponse { result: r, .. } if r == result));
    }
    server.start_loading();
    let mut out = Outbox::default();
    let heard = server.receive(9, &request(VERSION, CONTENT, b"Alice"), b"", &mut out).unwrap();
    assert_eq!(heard.refused, Some((9, original_join::ALREADY_STARTED)));
}

/// The join's bytes as the puppet sends them: the 0x23 datagram (result 1, block, slot, the
/// next tick), then in pre-game ticks the options, the sixteen blocks with the joiner's marked
/// ready, its block again for its slot, and the 0x23 with result 0.
#[test]
fn a_join_is_the_original_sequence() {
    let mut net = Net::new(2);
    net.run_until(100, &|n| n.heard.iter().any(|h| h.complete.is_some()));
    let options = net.guests[0].options().expect("the options");
    assert_eq!(options.map, b"probe.scn");
    let own = net.guests[0].block(1).expect("its block");
    assert_eq!((own.kind, own.ready, own.name), (lobby::BLOCK_HUMAN, 1, &b"Alice"[..]));
    let host = net.guests[0].block(0).expect("the host's block");
    assert_eq!((host.kind, host.name), (lobby::BLOCK_HUMAN, &b"Host"[..]));
    assert_eq!(net.guests[0].seat(), Some((1, 1)), "slot 1, block 1");
}

/// A migrated host waits for the others' reconnection requests (0x37), answers each with its
/// slot and the next tick (0x38), and once all are back resumes: the slot infos (0x7c) for
/// every person and the restart (0x91) ride the first running tick.
#[test]
fn a_migrated_host_takes_the_others_back_and_resumes() {
    let mut seats = [Seat { human: false, slot: migration::NO_SLOT, firewalled: false, out: false };
        crate::original_server::WORLD_PLAYERS as usize];
    for seat in &mut seats[1..=3] {
        *seat = Seat { human: true, slot: migration::NO_SLOT, firewalled: false, out: false };
    }
    seats[2].slot = FROM_HOST;
    let mut server = Box::new(Server::migrated(config(3), seats, 2, 900, 2));
    assert_eq!(server.phase(), Phase::Reconnecting);
    for (peer, player) in [(7u32, 1u32), (8, 3)] {
        let request = Engine::ReconnectionRequest { tick: 899, player };
        let mut bytes = [0u8; 16];
        let route = Route { for_slot: EVERYONE, from_slot: EVERYONE };
        let length = engine::encode(route, &request, &mut bytes).unwrap() as usize;
        let mut out = Outbox::default();
        let heard = server.receive(peer, &bytes[..length], b"10.0.0.7", &mut out).unwrap();
        let (_, slot, _) = heard.joined.expect("taken back");
        let (_, answer) = engine::decode(out.iter().next().unwrap().1).unwrap();
        assert_eq!(answer, Engine::ReconnectionResponse { result: 0, slot, tick: 900 });
    }
    let mut resumed = false;
    let mut tick = None;
    for _ in 0..200 {
        let mut out = Outbox::default();
        let heard = server.elapse(50, &mut out);
        resumed |= heard.resumed;
        if let Some(sent) = heard.tick.filter(|t| t.count > 0) {
            tick = Some(sent);
            break;
        }
        for slot in [1u8, 2] {
            let number = server.sent.map(|s| s.number).unwrap_or(0);
            let ack = Engine::TickResponse { first: 0, number, second: 0, count: 0, messages: &[] };
            let mut bytes = [0u8; 16];
            let route = Route { for_slot: EVERYONE, from_slot: slot };
            let length = engine::encode(route, &ack, &mut bytes).unwrap() as usize;
            let peer = server.peer(slot).unwrap();
            server.receive(peer, &bytes[..length], b"", &mut Outbox::default()).unwrap();
        }
    }
    assert!(resumed, "everyone back: resumed within the cut wait");
    let tick = tick.expect("a running tick");
    let mut kinds = [0u8; 256];
    original_game::split(tick.inputs(), tick.count, &mut kinds).unwrap();
    let kinds = &kinds[..usize::from(tick.count)];
    assert_eq!(kinds, [0x7c, 0x7c, 0x7c, 0x91], "three people, then the restart");
    assert_eq!(&tick.inputs()[5..7], &[1, 1], "player 1 back at slot 1");
    // Each counted 899 ticks where the host had 900 as its next, so their reports lack one.
    assert_eq!((server.reported(1, 899), server.reported(2, 900)), (900, 901));
    let ahead = server.next_number + 7;
    assert_eq!(server.reported(1, ahead), ahead, "no tick of that number: as it came");
}

/// Guests the host marked as unable to host, in every arrangement of four people's seats: the
/// 0x6a each guest hears differs from an unmarked game's in the flag's byte alone, and is the
/// same to the byte with nobody marked; every guest elects the lowest seat not marked, or the
/// lowest of all when every one is; and with that one lost too, the ones left elect the next
/// by the same marks. A mark after the 0x6a went out is refused.
#[test]
fn an_unmarked_player_is_elected_over_any_marked_one() {
    for marked in 0u32..8 {
        let mut net = Net::new(4);
        net.marked = marked;
        net.run_until(400, &|n| n.running());
        assert!(!net.server.pass_over(1), "too late");
        for (player, at) in [(2u8, 0u32), (3, 1), (4, 2)] {
            let flag = u8::from(marked & 1 << at != 0);
            let slot = net.server.slot_of(at).expect("in the game");
            let mut slots = std::vec![0, 0x6a, EVERYONE, FROM_HOST, 0, player, slot, flag];
            slots.extend_from_slice(&[10, 0, 0, 0]);
            slots.extend_from_slice(b"10.0.0.9\0\0");
            let heard = |bytes: &Vec<u8>| bytes.windows(slots.len()).any(|w| w == slots);
            assert!(net.sent.iter().any(heard), "marks {marked:03b}: player {player}'s 0x6a");
        }
        let lowest = |gone: u8| {
            let left = (2u8..=4).filter(|p| *p != gone);
            let open = left.clone().find(|p| marked & 1 << (p - 2) == 0);
            open.or(left.clone().next()).expect("somebody")
        };
        let first = lowest(0);
        for at in 0..3u8 {
            let own = at + 2;
            let guest = &mut net.guests[usize::from(at)];
            let outcome = guest.elect(&|_| false).expect("elected");
            let hosts = Outcome::Host { reconnects: 2 };
            let wanted = if own == first { hosts } else { Outcome::Join { player: first } };
            assert_eq!(outcome, wanted, "marks {marked:03b}, player {own}");
        }
        // The one elected comes back as the host and the others in slots; then it is lost.
        let mut seats = [0u8, 1, 2, 3, 4].map(|p| net.guests[0].seat_of(p).expect("a seat"));
        for player in 2..=4u8 {
            seats[usize::from(player)].slot = if player == first { FROM_HOST } else { player };
        }
        for own in (2..=4u8).filter(|p| *p != first) {
            let next = lowest(first);
            let hosts = Outcome::Host { reconnects: 1 };
            let wanted = if own == next { hosts } else { Outcome::Join { player: next } };
            let mut table = seats;
            assert_eq!(migration::elect(&mut table, own), Some(wanted), "{marked:03b}, {own}");
        }
    }
}

/// Under a NeoEE host, which marks nobody, the port's clients mark the other NeoEE players:
/// whatever mix of ports and NeoEE joins, everyone has the same marks by the start, on the NeoEE
/// players alone, and a port is elected while there is one. With a host that loads as anything
/// else the clients send no 0x6a at all. A NeoEE player whose flag is set already, as chance sets
/// it, is sent no mark and keeps its flag, and the others are marked all the same; the host's own
/// flag changes nothing.
#[test]
fn ports_mark_the_other_neoee_players_under_a_neoee_host() {
    for (ports, case) in (0u32..8).flat_map(|p| (0..4).map(move |case| (p, case))) {
        let mut net = Net::new(4);
        net.original_host = true;
        net.host_flagged = case == 3;
        net.marked = if case == 1 { 0b010 } else { 0 };
        for (at, guest) in net.guests.iter_mut().enumerate() {
            guest.speak_neoee(ports & 1 << at != 0);
        }
        net.lose_loaded = 1000;
        net.run_until(400, &|n| n.server.phase() == Phase::Loading && n.loaded_sent >= 3);
        for percent in [21, 42, 60, 60, 80, 100] {
            // The port's host says each fifth once.
            if case != 2 {
                net.server.load_percent(0, percent);
            }
            for at in (0..3u8).filter(|at| ports & 1 << at == 0) {
                let mut out = guest::Outbox::default();
                net.guests[usize::from(at)].load_percent(at + 1, percent, &mut out);
                net.guest_sent(u32::from(at), &out);
            }
        }
        net.lose_loaded = 0;
        net.run_until(600, &|n| n.running());
        let neoee = if case != 2 && ports != 0 { !ports & 0b111 } else { 0 };
        let sent = (neoee & !net.marked).count_ones() * ports.count_ones();
        assert_eq!(net.marks_sent, sent, "{ports:03b}, case {case}");
        let marks = net.marked | neoee;
        for guest in &net.guests {
            let host = guest.seat_of(1).expect("a seat");
            assert_eq!(host.firewalled, case == 3, "{ports:03b}, case {case}: the host's");
            for (player, other) in [(2u8, 0u32), (3, 1), (4, 2)] {
                let seat = guest.seat_of(player).expect("a seat");
                let marked = marks & 1 << other != 0;
                assert_eq!(seat.firewalled, marked, "{ports:03b}, case {case}: {player}");
            }
        }
        net.run_until(2000, &|n| n.agreed() >= 5);
        let first = if marks == 0b111 { 2 } else { marks.trailing_ones() + 2 };
        let outcome = net.guests[crate::index(first - 2)].elect(&|_| false);
        assert_eq!(outcome, Some(Outcome::Host { reconnects: 2 }), "{ports:03b}, case {case}");
    }
}

/// A client's request to pause (0x39) is the host's to act on: reported, not queued.
#[test]
fn a_pause_request_is_reported_to_the_host() {
    let mut net = Net::new(2);
    net.run_until(400, &|n| n.running());
    let mut request = [0u8; 4];
    request[1..4].copy_from_slice(&[0x39, FROM_HOST, 1]);
    let peer = net.server.peer(1).unwrap();
    let mut out = Outbox::default();
    let heard = net.server.receive(peer, &request, b"", &mut out).unwrap();
    assert_eq!(heard.pause_request, Some(1));
    assert_eq!(net.server.queued, 0, "not an input");
}

/// Everyone's progress loading reaches everyone (0x94): a client's goes through the host's
/// next tick to the other client and back to itself, and the host's own goes out with it. A
/// percentage past 100 is held there, and a row past the sixteenth has no bar.
#[test]
fn everyone_sees_the_others_load() {
    let mut net = Net::new(3);
    net.lose_loaded = 1000;
    net.run_until(400, &|n| n.server.phase() == Phase::Loading && n.loaded_sent >= 2);
    let mut out = guest::Outbox::default();
    net.guests[0].load_percent(1, 40, &mut out);
    net.guest_sent(0, &out);
    net.server.load_percent(0, 60);
    let rows = |p: &lobby::Percents| [p.row(0), p.row(1), p.row(2)];
    net.run_until(200, &|n| n.guests.iter().all(|g| rows(g.percents()) == [60, 40, 0]));
    assert_eq!(rows(net.server.percents()), [60, 40, 0], "and the host itself");
    net.lose_loaded = 0;
    net.run_until(600, &|n| n.running());
    net.run_until(2000, &|n| n.agreed() >= 5);
    let mut percents = lobby::Percents::default();
    percents.note(3, 500);
    percents.note(99, 50);
    assert_eq!((percents.row(3), percents.row(99)), (100, 0), "held, and no bar");
}

/// Whole games of four people with one datagram in twenty damaged, from the first request to
/// the end, while people give orders, pause, ask to pause and leave, and the host at last
/// leaves too: whatever each side is sent is taken or refused, and nobody's game ends in a
/// panic. Some of the games get as far as running, or the noise would only test the lobby.
#[test]
fn damaged_datagrams_never_stop_a_game() {
    let mut ran = 0;
    for seed in 0..400 {
        let mut net = Net::new(4);
        net.noise = Some(Rng::new(seed));
        let mut draws = Rng::new(seed + 1_000);
        let mut gone = false;
        for step in 0..900 {
            net.step();
            let at = draws.below(3) as usize;
            let mut out = guest::Outbox::default();
            let seated = net.guests[at].seat().is_some();
            match draws.below(60) {
                0..=9 if seated => {
                    let _ = net.guests[at].input(&[0, 0x8a, EVERYONE, 0, 0], &mut out);
                }
                10 if seated => net.guests[at].leave(&mut out),
                11 => net.server.pause(),
                12..=15 => net.server.unpause(),
                16..=20 => {
                    let _ = net.server.input(&[0, 0x8a, EVERYONE, 0, 0]);
                }
                21 if step > 600 && !gone => {
                    net.server.host_leaves(&mut Heard::default());
                    gone = true;
                }
                _ => {}
            }
            net.guest_sent(u32::try_from(at).unwrap(), &out);
            if gone {
                let mut out = Outbox::default();
                net.server.repeat_farewell(&mut out);
                net.server_sent(&out);
            }
            ran += u32::from(step == 599 && net.host.ticks > 0);
        }
    }
    assert!(ran >= 100, "{ran} games ran");
}
