//! Every peer of a party records the game it plays (`crate::tape`), and each recording is then
//! watched as the program watches one (`--replay FILE`), on its own, with no network: the host's,
//! a joiner's, one of a person who left, and one of a peer that was elected to host.

use super::*;
use crate::tape::Recorder;
use crate::tests::replays::{File, replaying};
use lockstep::replay_network::Step;
use lockstep::{original_server, original_server_game};

/// The parties' recordings, one a peer; none unless the party is recorded.
pub(super) struct Tapes {
    files: Vec<File>,
    recorders: Vec<Recorder>,
}

/// Each started game's peer on its world (`super::peers_of`), recording from here on when
/// `trouble` says, its world at its start and its words those the program records.
pub(super) fn peers_of(
    started: Vec<Started>,
    (worlds, players): (&[Box<World<'_>>], &[Beside<'_, '_>]),
    trouble: Trouble,
    seed: u64,
) -> (Vec<Option<Peer>>, Tapes) {
    let words: Vec<_> = started.iter().map(|s| Machine::options(s).start_arguments()).collect();
    let mut peers = super::peers_of(started, worlds, trouble, seed);
    let mut tapes = Tapes { files: Vec::new(), recorders: Vec::new() };
    for (at, world) in worlds.iter().enumerate().filter(|_| trouble.recorded) {
        let triggers = players[at].1.as_ref().map(|r| &r.triggers);
        let (file, recorder) = recorder((seed, at), (world, triggers), &words[at]);
        tapes.recorders.push(recorder);
        tapes.files.push(file);
        peers[at].as_mut().expect("a peer starting").record();
    }
    let recorded = if trouble.recorded { worlds.len() } else { 0 };
    assert_eq!(peers.len(), worlds.len(), "a peer a world");
    assert_eq!((tapes.files.len(), tapes.recorders.len()), (recorded, recorded), "one a peer");
    (peers, tapes)
}

/// A recorder of the game `seed` on the world of peer `at` and its triggers, as they start, and
/// its file; `words`
/// start the same game.
pub(super) fn recorder(
    (seed, at): (u64, usize),
    (world, triggers): (&World<'_>, Option<&game::triggers::Triggers<'_>>),
    words: &[String],
) -> (File, Recorder) {
    let file = File::new(&format!("party-{seed}-{at}"));
    let (start, players) = (crate::snapshot(world, triggers), world.player_count());
    let recorder = Recorder::new(file.0.clone(), &start, players, ("a party", words));
    assert!(words.iter().any(|w| w == "--lan-seed"), "a LAN game's words: {words:?}");
    assert_eq!(recorder.turns(), 0, "nothing played yet");
    (file, recorder)
}

/// Watches peer `at`'s recording: it plays whole, every checksum agreeing, to the world its peer
/// ended with, at `ended`'s tick and checksum.
pub(super) fn watch(at: usize, file: &File, ended: (u32, u64)) {
    let each = &mut |now: crate::tests::replays::Now<'_, '_, '_>| (!now.over()).then(Vec::new);
    let watched = crate::tests::replays::play(&replaying(file), 50, each).unwrap();
    assert_eq!(watched.failed, None, "peer {at}: every checksum agreed");
    assert_eq!(watched.progress.0, watched.progress.1, "peer {at}: to its end");
    assert_eq!((watched.tick, watched.checksum), ended, "peer {at}: its last world");
    eprintln!("peer {at}: {} ticks played back", watched.progress.0);
}

/// The checksums other machines reported to peer `at` in its recording `file`, of the ticks it
/// summed itself, and how many of them are its own: a recording alone says where a game parted.
fn reports(at: usize, file: &File) -> (u32, u32) {
    let bytes = std::fs::read(&file.0).unwrap();
    let replay = lockstep::replay::Replay::parse(&bytes).unwrap();
    let mut own = BTreeMap::new();
    let mut reported = Vec::new();
    let mut turns = 0u32;
    for record in replay.records() {
        let lockstep::replay::Record::Network(step) = record.unwrap() else { continue };
        match lockstep::replay_network::decode(step).unwrap() {
            Step::Open { .. } => turns += 1,
            Step::Summed { number, checksum } => _ = own.insert(number, checksum),
            Step::Reported { number, checksum, .. } => reported.push((number, checksum)),
            Step::OutOfSync { number, .. } => panic!("peer {at}: out of sync at {number}"),
            _ => {}
        }
    }
    assert!(!own.is_empty(), "peer {at}: no checksum of its own in {turns} turns");
    let known: Vec<_> = reported.iter().filter_map(|(n, sum)| Some((own.get(n)?, sum))).collect();
    let equal = known.iter().filter(|(own, sum)| own == sum).count();
    eprintln!("peer {at}: {} bytes, {} sums, {} reported", bytes.len(), own.len(), known.len());
    // The last of them may still be on its way.
    assert!(at != 0 || own.len() < 3 || !known.is_empty(), "the host hears the others");
    (u32::try_from(known.len()).unwrap(), u32::try_from(equal).unwrap())
}

impl Tapes {
    /// What peer `at` did in the frame that left its `world` as it is.
    pub fn take(&mut self, at: usize, peer: &mut Peer, world: &World<'_>) {
        assert_eq!(peer.log().is_some(), !self.recorders.is_empty(), "both or neither");
        if let (Some(recorder), Some(log)) = (self.recorders.get_mut(at), peer.log()) {
            recorder.network(log, world.tick()).unwrap();
            assert_eq!(recorder.first_tick() + recorder.turns(), world.tick(), "every tick");
        }
    }

    /// Watches every recording: each plays whole, every checksum agreeing, to the world its peer
    /// ended with, whose checksums are `ended`.
    pub fn watch(self, ended: &[(u32, u64)]) {
        assert!(self.files.is_empty() || self.files.len() == ended.len(), "an end a peer");
        drop(self.recorders);
        for (at, file) in self.files.iter().enumerate() {
            if let Some(folder) = std::env::var_os("EE_LAN_RECORD") {
                let kept = std::path::Path::new(&folder).join(format!("peer-{at}.rec"));
                std::fs::copy(&file.0, kept).expect("a folder for the recordings");
            }
            watch(at, file, ended[at]);
            let told = reports(at, file);
            assert!(told.0 == told.1, "peer {at}: what was reported is what it had itself");
        }
    }
}

/// Four people and a computer player: everyone saves, the person whose peer is the last leaves,
/// the game pauses, then the host leaves and the next person is elected to host the others.
/// Each of the four recordings plays back to the world its peer ended with.
#[test]
fn every_peers_recording_plays_back() {
    if !data() {
        return;
    }
    let table = Table { people: 4, computers: 1, ..Table::default() };
    let Some(started) = meet(&table) else { return };
    let happenings = [
        (150, Happening::Save),
        (300, Happening::Leave(3)),
        (500, Happening::Pause(1)),
        (700, Happening::Leave(0)),
    ];
    let trouble = Trouble { recorded: true, ..Trouble::default() };
    let played = play(started, (21, length(1300)), trouble, &happenings);
    assert_eq!(played.playing, [1, 2], "{:?}", played.ticks);
    assert!(played.notes[1].iter().any(|n| matches!(n, Note::Migrated { .. })), "elected");
}

/// A machine that stands still makes the host grant many ticks at once (`won::playing::owed`):
/// the recordings of the host, of that machine and of a third play back all the same. How many
/// each communications tick grants follows how soon the machines answer, so a busy one plays the
/// game in fewer of them; it is long enough for the first that asks for a checksum all the same.
#[test]
fn recordings_hold_the_long_grants() {
    if !data() {
        return;
    }
    let table = Table { people: 3, computers: 2, ..Table::default() };
    let Some(started) = meet(&table) else { return };
    let stalls = [(0, Happening::Stall(1, 15_000)), (300, Happening::Stall(2, 10_000))];
    let trouble = Trouble { recorded: true, ..Trouble::default() };
    let most = original_server_game::INTERVAL_MAX_MS * 20 / 1000;
    let ticks = (original_server::CHECKSUM_FIRST + 2) * most;
    let played = play(started, (22, length(ticks)), trouble, &stalls);
    undisturbed(&played);
    assert!(played.stride > 1, "more than a tick in some frame");
    assert_eq!(played.playing, [0, 1, 2], "nobody left");
}

/// A party saves, breaks up and meets again over the host's save: every peer resumes the same
/// world (each one's loaded state the host's, compared whole), plays on recorded, and each
/// recording, of a game started from a save, plays back alone to its peer's last world.
#[test]
fn a_resumed_party_records_and_plays_back() {
    if !data() {
        return;
    }
    let table = Table { people: 3, computers: 1, ..Table::default() };
    let Some(started) = meet(&table) else { return };
    let first = play(started, (71, 460), Trouble::default(), &[(400, Happening::Save)]);
    let again = Table { save: Some(first.saves[0][0].clone()), ..table };
    let started = meet(&again).unwrap();
    assert!(started.iter().all(|s| matches!(s.build, Build::Resumed(..))), "resumed");
    let mut machines: Vec<Machine> = started.iter().map(Machine::of).collect();
    let digests: Vec<_> = machines
        .iter_mut()
        .map(|machine| {
            let mut world = machine.sim.world().unwrap();
            crate::resume_table(&machine.options, Some(&mut world)).unwrap();
            (world.tick(), Digest::of(&world))
        })
        .collect();
    for (at, (tick, digest)) in digests.iter().enumerate() {
        assert!(*tick >= 400, "peer {at} well into its game: {tick}");
        assert_eq!(*tick, digests[0].0, "peer {at} at the host's tick");
        assert_eq!(digest.differing(&digests[0].1).collect::<Vec<_>>(), [], "peer {at}'s world");
    }
    let trouble = Trouble { recorded: true, ..Trouble::default() };
    let played = play(started, (72, 460 + length(600)), trouble, &[(700, Happening::Pause(1))]);
    undisturbed(&played);
}

/// Two people play a scenario with its triggers and the computer players nobody sits on, the
/// joiner's copy fetched from the host, and each records it: both recordings play back.
/// Skipped, saying so, when no file seats two.
#[test]
fn a_scenario_party_records_and_plays_back() {
    if !data() {
        eprintln!("SKIPPED: no game data under game/");
        return;
    }
    let Some(path) = tests::scenario_for(2) else { return };
    let table = Table { people: 2, scenario: Some(path), ..Table::default() };
    let Some(started) = meet(&table) else { return };
    let trouble = Trouble { recorded: true, ..Trouble::default() };
    let played = play(started, (73, length(800)), trouble, &[(200, Happening::Pause(1))]);
    undisturbed(&played);
}

/// Two people play and a third watches from an observer's seat (`setup::Kind::Observer`): all
/// three games agree, and each one's recording, the observer's too, plays back.
#[test]
fn an_observers_recording_plays_back() {
    if !data() {
        return;
    }
    let table = Table { people: 3, computers: 1, observers: vec![2], ..Table::default() };
    let Some(started) = meet(&table) else { return };
    let trouble = Trouble { recorded: true, ..Trouble::default() };
    let played = play(started, (74, length(900)), trouble, &[]);
    undisturbed(&played);
    assert_eq!(played.playing, [0, 1, 2], "the observer stays to the end");
}
