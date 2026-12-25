//! A party that breaks up and meets again: the game saved by everyone, hosted from the save,
//! and played on (`crate::lan_saves`).

use super::*;
use crate::lan_saves::Table as Start;

/// A peer's save of `world`, written as `crate::save_shared` writes a random map's, in a folder
/// of its own.
pub(super) fn write(
    world: &World<'_>,
    table: &Start,
    (seed, at): (u64, usize),
    name: &str,
) -> std::path::PathBuf {
    let folder = format!("party-saves-{}-{seed}-{at}", std::process::id());
    let name = name.strip_suffix(".ees").unwrap_or(name);
    let file = std::env::temp_dir().join(folder).join(format!("{name}.eesv"));
    let labels = crate::sim::Labels::new();
    let groups = crate::control_groups::Groups::default();
    crate::save_world(world, None, &file, (&[], (&labels, &groups), Some(table))).unwrap();
    file
}

/// The game in `world` goes on from its save in `file`, as one resumed from it does: what a save
/// leaves out is afresh (a path search that waits, the sub-sector graph), and then comes the
/// draw the start of every game makes on the file's generator (the 0x2d, `notes/parity.md`
/// 7.10), so a resumed game is never draw for draw the one that was not interrupted.
pub(super) fn go_on_from(file: &std::path::Path, world: &mut World<'_>) {
    let before = world.tick();
    crate::lan_saves::load(&std::fs::read(file).unwrap(), world, 0b10).unwrap();
    world.draw_game_start();
    assert_eq!(world.tick(), before, "the same moment");
}

fn named(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

/// Four people and two computers play a random map, save twice, and play on in quiet. The same
/// people meet again over a guest's automatic save, nobody else having the file, and play on in
/// quiet too: at every tick everyone agrees, and the game is the one that went on from that save
/// without leaving the table ([`go_on_from`]). Then they meet over the host's own save, the
/// joiners numbered as an original host numbers its clients, and play on with orders.
#[test]
fn a_saved_party_meets_again_and_plays_on() {
    if !data() {
        return;
    }
    let table = Table { people: 4, computers: 2, ..Table::default() };
    let Some(started) = meet(&table) else { return };
    let (at, more) = (1400, length(840));
    let quiet = Trouble { quiet: Some(at - 200), from_save: true, ..Trouble::default() };
    let saving = [(at, Happening::Save), (at + 14, Happening::AutoSave)];
    let whole = play(started, (41, at + more), quiet, &saving);
    undisturbed(&whole);
    assert!(whole.saves.iter().all(|s| s.len() == 2), "two saves each: {:?}", whole.saves);
    let again = Table { save: Some(whole.saves[2][1].clone()), ..table.clone() };
    let started = meet(&again).unwrap();
    assert!(started.iter().all(|s| matches!(s.build, Build::Resumed(..))), "resumed");
    let quiet = Trouble { quiet: Some(0), ..Trouble::default() };
    let resumed = play(started, (42, at + more), quiet, &[]);
    undisturbed(&resumed);
    assert!(resumed.compared > more / 8, "compared at {} ticks", resumed.compared);
    let mut same = 0;
    for (tick, (sum, whole_state)) in &resumed.seen {
        let Some((first, first_state)) = whole.seen.get(tick) else { continue };
        if let (Some(a), Some(b)) = (first_state, whole_state) {
            assert_eq!(a.differing(b).collect::<Vec<_>>(), [], "the whole state at {tick}");
        }
        assert_eq!(first, sum, "the game that went on, at tick {tick}");
        same += 1;
    }
    assert!(same > more / 8, "the two games share {same} ticks");
    let again = Table { save: Some(whole.saves[0][0].clone()), from_zero: true, ..table };
    let busy = play(meet(&again).unwrap(), (43, at + more), Trouble::default(), &[]);
    undisturbed(&busy);
}

/// Each machine of `started` plays `ticks` on as the app does: its session takes the save up,
/// has the peer, and steps the world from its own real clock, which begins at nothing though a
/// resumed world is well into its game. With `folder` the host asks for a save halfway, which
/// every machine writes there, in a folder of its own, as the app writes one
/// (`crate::save_shared`). Every world's checksum at the end is the others'.
fn through_sessions(started: Vec<Started>, ticks: u32, folder: Option<&std::path::Path>) {
    let people: Vec<u8> = started.iter().map(|s| s.own).collect();
    let (mut machines, mut kept) = (Vec::new(), Vec::new());
    for started in &started {
        let mut options = Machine::options(started);
        options.table.clone_from(&started.table);
        options.sitting.clone_from(&started.sitting);
        let (scene, _, (sim, data, labels)) = crate::load_sources(&here(), &options).unwrap();
        let (script, _) = crate::scenario_script(&here(), &options, true).unwrap();
        let sim = sim.expect("a game");
        kept.push((crate::fresh_save(&sim, scene.as_ref(), &options), labels));
        machines.push(Machine { options, sim, data, script });
    }
    let (mut worlds, mut players, mut sessions) = (Vec::new(), Vec::new(), Vec::new());
    for (at, (machine, (fresh, labels))) in machines.iter_mut().zip(kept).enumerate() {
        let Machine { options, sim, data, script } = machine;
        let setup = crate::computer_setup(sim);
        let mut world = sim.world().unwrap();
        let resumed = crate::resume_table(options, Some(&mut world)).unwrap();
        let beside = (Some(&mut *world), data.as_ref(), Some(setup));
        players.push(crate::scenario_players(beside, script.as_mut(), options).unwrap());
        // What `crate::begin` and `crate::play` keep in the session for a save.
        let mut session = crate::session::Session::with_tape(labels, options.tape.clone());
        session.source = options.scenario.as_ref().map(std::path::PathBuf::from);
        session.table.clone_from(&options.table);
        let described = options.random.as_deref().map(crate::setup::Settings::parse);
        session.map_seed = described.map(|settings| settings.unwrap().seed);
        session.fresh = fresh.map(Box::new);
        session.saves_to = folder.map(|folder| folder.join(at.to_string()));
        let thinking = (data.as_ref(), Some(setup));
        let saved = crate::players_saved(Some(&*world), thinking, &session, options);
        session.players = Box::new(saved);
        if let Some(resumed) = resumed {
            resumed.take_up(&mut session);
        }
        worlds.push(world);
        sessions.push(session);
    }
    let loaded = worlds[0].tick();
    let mut peers = peers_of(started, &worlds, Trouble::default(), 61);
    for (session, peer) in sessions.iter_mut().zip(&mut peers) {
        session.network = peer.take();
    }
    let mut asked = folder.is_none();
    let mut seen: BTreeMap<u32, u32> = BTreeMap::new();
    let begun = std::time::Instant::now();
    while worlds.iter().any(|w| w.tick() < loaded + ticks) {
        assert!(begun.elapsed().as_secs() < 180, "stuck: {:?}", worlds.iter().map(|w| w.tick()));
        if !asked && worlds[0].tick() >= loaded + ticks / 2 {
            let host = sessions[0].network.as_mut().expect("the host");
            assert!(host.request_save(PARTY_SAVE, Asked::Screen), "asked");
            asked = true;
        }
        for at in 0..worlds.len() {
            let session = &mut sessions[at];
            assert!(session.fixed_frame.is_none(), "the real clock");
            let played = session.tick();
            assert!(played <= begun.elapsed() + std::time::Duration::from_secs(60), "{played:?}");
            session.network.as_mut().expect("in the game").playing().pass(5, false);
            let (computers, running) = &mut players[at];
            let scenario = (computers.as_mut(), running.as_mut());
            let own = (people[at], session);
            let before = worlds[at].tick();
            crate::triggers::advance_networked(&mut worlds[at], scenario, own, &[]).unwrap();
            if worlds[at].tick() == before {
                continue;
            }
            let counters = OriginalCounters::default();
            let (tick, sum) = (worlds[at].tick(), worlds[at].original_checksum(counters));
            assert_eq!(*seen.entry(tick).or_insert(sum), sum, "peer {at} at tick {tick}");
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    crate::save_writer::finish();
}

/// The name the host's save goes by, as the original's own requests give one.
const PARTY_SAVE: &str = "party.ees";

/// Two people and a computer meet again over a save, and each machine plays on as the app does
/// ([`through_sessions`]).
#[test]
fn a_resumed_party_plays_on_through_its_sessions() {
    if !data() {
        return;
    }
    let table = Table { people: 2, computers: 1, ..Table::default() };
    let Some(started) = meet(&table) else { return };
    let first = play(started, (61, 440), Trouble::default(), &[(400, Happening::Save)]);
    let again = Table { save: Some(first.saves[0][0].clone()), ..table };
    through_sessions(meet(&again).unwrap(), 60, None);
}

/// The saves the app writes in the original's format (`.ees`) bring a party together too: three
/// people and two computers on a random map, whose save the app makes with no file behind it;
/// then the same people over that save, whose own save is written over it; two people on a
/// scenario, likewise; and the people of a game NeoEE saved. They sit down in another order each
/// time, and every machine's file seats everyone by name on their own player, whoever hosts; the
/// party plays on from the last one, in step.
#[test]
fn a_party_meets_over_the_originals_format_again_and_again() {
    if !data() {
        return;
    }
    let folder = std::env::temp_dir().join(format!("party-ees-{}", std::process::id()));
    let table = Table { people: 3, computers: 2, ..Table::default() };
    let theirs = here().join("game/saves/neoee-2026-12-20/neoee-29-end.ees");
    let mut meetings = vec![("random", table)];
    if let Some(path) = tests::scenario_for(2) {
        let table = Table { people: 2, scenario: Some(path), ..Table::default() };
        meetings.push(("scenario", table));
    }
    if theirs.exists() {
        let names = people_of(&theirs);
        let people = names.len();
        meetings.push(("neoee", Table { people, save: Some(theirs), names, ..Table::default() }));
    }
    for (what, mut table) in meetings {
        let mut players: Option<BTreeMap<String, u8>> = None;
        for meeting in 0..2 {
            let Some(started) = meet(&table) else { return };
            let own: Vec<u8> = started.iter().map(|s| s.own).collect();
            let plays = |table: &Table, own: &[u8]| -> BTreeMap<String, u8> {
                own.iter().enumerate().map(|(at, p)| (table.name(at), *p)).collect()
            };
            let now = plays(&table, &own);
            assert_eq!(players.get_or_insert(now.clone()), &now, "{what} {meeting}: the same");
            let folder = folder.join(format!("{what}-{meeting}"));
            through_sessions(started, 90, Some(&folder));
            // The next meeting is over the file of the last to sit down, not the host's.
            let last = folder.join((table.people - 1).to_string()).join(PARTY_SAVE);
            assert!(last.exists(), "{what} {meeting}: written");
            let mut names: Vec<String> = (0..table.people).map(|at| table.name(at)).collect();
            assert_eq!(people_of(&last), sorted_by(&names, &own), "{what} {meeting}: by name");
            names.rotate_left(1);
            table = Table { people: table.people, save: Some(last), names, ..Table::default() };
        }
        let started = meet(&table).unwrap();
        assert!(started.iter().all(|s| matches!(s.build, Build::SavedGame(_))), "the file");
        for (at, started) in started.iter().enumerate() {
            let player = players.as_ref().and_then(|p| p.get(&table.name(at)));
            assert_eq!(player, Some(&started.own), "{what}: the person in seat {at}");
        }
        let ticks = Machine::of(&started[0]).sim.world().unwrap().tick() + length(400);
        undisturbed(&play(started, (72, ticks), Trouble::default(), &[]));
    }
    let _ = std::fs::remove_dir_all(&folder);
}

/// `names` in the order of the players they play.
fn sorted_by(names: &[String], players: &[u8]) -> Vec<String> {
    let mut pairs: Vec<_> = players.iter().zip(names).collect();
    pairs.sort();
    pairs.into_iter().map(|(_, name)| name.clone()).collect()
}

/// Three people and a computer; one leaves before the save. They meet again at other seats,
/// under another host: each plays the player of their name, the leaver is back in the game,
/// and orders run. Then with one missing and a newcomer in that place; then with one missing
/// and nobody instead, whose player stays in the game.
#[test]
fn people_come_back_in_any_order() {
    if !data() {
        return;
    }
    let table = Table { people: 3, computers: 1, ..Table::default() };
    let Some(started) = meet(&table) else { return };
    let happenings = [(300, Happening::Leave(2)), (500, Happening::Save)];
    let first = play(started, (51, 600), Trouble::default(), &happenings);
    assert_eq!(first.out & (1 << 3), 1 << 3, "the leaver is out");
    let file = first.saves[1][0].clone();
    let meetings: [(&[&str], &[u8]); 3] = [
        (&["P2", "P0", "P1"], &[3, 1, 2]),
        (&["P1", "New", "P0"], &[2, 3, 1]),
        (&["P1", "P0"], &[2, 1]),
    ];
    for (at, (names, players)) in meetings.into_iter().enumerate() {
        let again = Table {
            people: names.len(),
            save: Some(file.clone()),
            names: named(names),
            ..Table::default()
        };
        let (started, said) = meet_hearing(&again).unwrap();
        let without = said.iter().any(|l| l.contains("Starting without P2. Nobody plays their"));
        assert_eq!(without, names.len() == 2, "{names:?}: {said:?}");
        let own: Vec<u8> = started.iter().map(|s| s.own).collect();
        assert_eq!(own, players, "{names:?}");
        let played = play(started, (52 + at as u64, length(1000)), Trouble::default(), &[]);
        undisturbed(&played);
        let out = if names.len() == 3 { 0 } else { 1 << 3 };
        assert_eq!(played.out & 0b1110, out, "{names:?}: who is out");
    }
}

/// The host's room over a save: one person more than it has is named and the room stays as it
/// was, as with a save of another build or one without its map; a person who comes late takes
/// their own place; a joiner the file does not reach says so to everyone.
#[test]
fn the_room_says_why_a_save_is_not_played() {
    let Ok(mut host) = LanSession::open_on(&here(), ("Ann", SIZE), lan::Ports::ANY) else {
        return;
    };
    (host.game_port, host.transfer_port) = (0, 0);
    host.host();
    let folder = std::env::temp_dir().join(format!("party-refused-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let start = crate::lan_saves::tests::table();
    let world = [&b"EESV"[..], &game::save::VERSION.to_le_bytes(), b"rest"].concat();
    let older = [&b"EESV"[..], &(game::save::VERSION - 1).to_le_bytes(), b"rest"].concat();
    let cases = [
        ("bare.eesv", world.clone(), "older build"),
        ("older.eesv", start.front(&older), "another build"),
        ("broken.eesv", start.front(&world)[..60].to_vec(), "cut short"),
    ];
    for (name, bytes, why) in cases {
        std::fs::write(folder.join(name), bytes).unwrap();
        host.choose_file(&folder.join(name), false);
        let said = host.chat.last().cloned().unwrap_or_default();
        assert!(said.contains(name) && said.contains(why), "{said}");
        assert!(host.chosen.is_none(), "not taken");
        host.modal = None;
    }
    let file = folder.join("good.eesv");
    std::fs::write(&file, start.front(&world)).unwrap();
    host.choose_file(&file, false);
    assert_eq!(host.chosen.as_deref(), Some(file.as_path()), "{:?}", host.chat);
    assert!(host.chat.iter().any(|l| l.contains("not in NeoEE")), "{:?}", host.chat);
    assert!(host.room_state().unwrap().plays_own_save(), "the port's own");
    // The server of the file is gone: the joiner, whose place is the sixth, cannot fetch it.
    host.serving = None;
    let mut joiner = LanSession::open_on(&here(), ("Zo\u{eb}", SIZE), host.ports).unwrap();
    (joiner.game_port, joiner.downloads) = (0, folder.join("theirs"));
    let mut both = vec![host, joiner];
    frames(&mut both, 2000, &|s| !s[1].listed.is_empty());
    let games = both[1].parts.games.expect("the game list");
    both[1].build.tree.node_mut(games).props.selected = 0;
    both[1].join();
    let told = |s: &[LanSession]| s[0].chat.iter().any(|l| l.contains("did not get the game file"));
    frames(&mut both, 2000, &told);
    assert!(told(&both), "host: {:?}, joiner: {:?}", both[0].chat, both[1].chat);
    let seat = (0..8).find(|at| both[0].room_state().unwrap().slot(*at).unwrap().client == 2);
    assert_eq!(seat, Some(5), "their own place");
    let _ = std::fs::remove_dir_all(&folder);
}

/// A random map with two computer players, saved and loaded into a world built afresh: field by
/// field the worlds are one at the load and at each tick after it, once what a load builds
/// afresh by design is rebuilt in the first too (as `game`'s campaign tests compare).
#[test]
fn a_random_maps_save_loads_into_the_world_it_left() {
    if !data() || !here().join(crate::skirmish::SCRIPTS).exists() {
        return;
    }
    let settings = crate::lan_saves::tests::table().settings;
    save_and_load(settings, 1400, 200);
}

/// The same for a game of any settings, for hunting: `EE_SAVE_LOAD` holds the settings as
/// `Settings::encode` writes them, `EE_SAVE_LOAD_AT` the tick of the save and `EE_SAVE_LOAD_AFTER`
/// the ticks to compare after it (defaults 1400 and 200). Without the first the test does nothing.
#[test]
fn a_random_map_of_the_environments_settings_saves_and_loads_alike() {
    let Ok(text) = std::env::var("EE_SAVE_LOAD") else { return };
    if !data() || !here().join(crate::skirmish::SCRIPTS).exists() {
        return;
    }
    let number = |name: &str, default: u32| {
        std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
    };
    let settings = crate::setup::Settings::parse(&text).unwrap();
    save_and_load(settings, number("EE_SAVE_LOAD_AT", 1400), number("EE_SAVE_LOAD_AFTER", 200));
}

/// Plays `settings`' random map for `save_at` ticks, saves, loads the save into a world built
/// afresh and plays both `after` ticks, the worlds the same field by field at every one.
fn save_and_load(mut settings: crate::setup::Settings, save_at: u32, after_ticks: u32) {
    for (at, slot) in settings.slots.iter_mut().enumerate() {
        slot.colour = u8::try_from(at).unwrap();
    }
    let words = ["--random-map".to_owned(), settings.encode(), "--player".into(), "1".into()];
    let mut options = crate::parse(&words).unwrap();
    options.people = Some(crate::setup::humans(&settings));
    let peers = std::env::var("EE_SAVE_LOAD_PEERS").is_ok();
    let [(mut sim, data, setup), (mut sim_again, data_again, _), (mut sim_third, data_third, _)] =
        [(); 3].map(|()| {
            let (_, _, (sim, data, _)) = crate::load_sources(&here(), &options).unwrap();
            let sim = sim.unwrap();
            let setup = crate::computer_setup(&sim);
            (sim, data, setup)
        });
    let step = |world: &mut World<'_>, computers: &mut Option<game::computer::Computers<'_>>| {
        let computers = computers.as_mut();
        let mut players = lockstep::Scenario { computers, triggers: None, events: None };
        world.step_with(&mut |w| lockstep::Players::think(&mut players, w));
    };
    let mut world = sim.world().unwrap();
    let players = (Some(&mut *world), data.as_ref(), Some(setup));
    let (mut computers, _) = crate::scenario_players(players, None, &options).unwrap();
    for _ in 0..save_at {
        step(&mut world, &mut computers);
    }
    let save = crate::snapshot(&world, None);
    game::save::rebuild_derived(&mut world);
    let mut again = sim_again.world().unwrap();
    crate::lan_saves::load(&save, &mut again, 2).unwrap();
    let players = (Some(&mut *again), data_again.as_ref(), Some(setup));
    let (mut computers_again, _) = crate::scenario_players(players, None, &options).unwrap();
    // Peers: the same file loaded into a world built apart, the check every LAN peer relies on.
    let mut third = sim_third.world().unwrap();
    crate::lan_saves::load(&save, &mut third, 2).unwrap();
    let players = (Some(&mut *third), data_third.as_ref(), Some(setup));
    let (mut computers_third, _) = crate::scenario_players(players, None, &options).unwrap();
    let mut checksum_differed = false;
    for after in 0..after_ticks {
        let mut peers_differ = BTreeSet::new();
        game::save::compare::differences(&again, &third, &mut |field, slot| {
            peers_differ.insert((field, slot));
        });
        assert!(
            peers_differ.is_empty(),
            "peers differ {after} ticks after loading: {peers_differ:?}"
        );
        assert_eq!(again.checksum(), third.checksum(), "peers' checksums {after} ticks on");
        let mut fields = BTreeSet::new();
        if !peers {
            game::save::compare::differences(&world, &again, &mut |field, slot| {
                fields.insert((field, slot));
            });
        }
        for (_, slot) in fields.iter().filter(|(field, _)| *field == "unit").take(3) {
            let at = usize::try_from(*slot).unwrap();
            let (a, b) = (format!("{:?}", world.units()[at]), format!("{:?}", again.units()[at]));
            let mut diff = String::new();
            for (x, y) in a.split(", ").zip(b.split(", ")).filter(|(x, y)| x != y) {
                diff.push_str(&format!("[{x} | {y}] "));
            }
            let queued = world.path_queued(world.units()[at].id);
            eprintln!("unit {slot} (a path waiting at the save: {queued}) differs: {diff}");
        }
        if std::env::var("EE_SAVE_LOAD_TOLERANT").is_ok() || peers {
            let same = world.checksum() == again.checksum();
            if after % 1000 == 0 || (!same && !checksum_differed) {
                eprintln!(
                    "{after} ticks after loading: {} fields differ from the unsaved game, \
                     checksums {}; the two loads agree",
                    fields.len(),
                    if same { "equal" } else { "DIFFER" }
                );
            }
            checksum_differed |= !same;
        } else {
            assert!(fields.is_empty(), "{after} ticks after loading: {fields:?}");
        }
        step(&mut world, &mut computers);
        step(&mut again, &mut computers_again);
        step(&mut third, &mut computers_third);
    }
}

/// The names of the people a save of the original's was played by, those who still play: the
/// room seats a person by the name in the file. Read at run time, so no name is written here.
pub(super) fn people_of(path: &std::path::Path) -> Vec<String> {
    let bytes = std::fs::read(path).unwrap();
    let parsed = scenario::Scenario::parse(&bytes).unwrap();
    let header = scenario::header::read(parsed.header_bytes).unwrap();
    let people = header.options.players[..8].iter().filter(|b| b.word_0 == 1);
    people.map(|b| b.name.iter().map(|c| char::from(*c)).collect()).collect()
}

/// The people of a game NeoEE saved meet over its file and play on: each has the player of
/// their name, whoever hosts, the joiners fetch the file from the host, and every tick both
/// worlds reach has one checksum. The last two are a mixed game of 2026-12-23, saved by the port
/// that hosted it and by its NeoEE guest: reloaded with NeoEE hosting, the port took NeoEE's
/// player for its own. Skipped without the user's saves.
#[test]
fn the_people_of_a_neoee_save_play_on() {
    let files = [
        "saves/neoee-2026-12-20/neoee-29-end.ees",
        "saves/neoee-2026-12-20/neoee-30-tick40.ees",
        "neoee-lab/mixed-port.ees",
        "neoee-lab/mixed-neoee.ees",
    ];
    for name in files {
        let save = here().join("game").join(name);
        if !data() || !save.exists() {
            eprintln!("SKIPPED: no {name}");
            continue;
        }
        let names = people_of(&save);
        assert!(names.len() >= 2, "people to meet");
        for turned in [false, true] {
            let mut names = names.clone();
            if turned {
                names.reverse();
            }
            let table =
                Table { people: names.len(), save: Some(save.clone()), names, ..Table::default() };
            let Some(started) = meet(&table) else { return };
            assert!(started.iter().all(|s| matches!(s.build, Build::SavedGame(_))), "the file");
            let own: Vec<u8> = started.iter().map(|s| s.own).collect();
            assert_eq!(people_of(&save), sorted_by(&table.names, &own), "{name}: by name");
            let mut machine = Machine::of(&started[0]);
            let begun = machine.sim.world().unwrap().tick();
            eprintln!("{name}: saved at tick {begun}, turned {turned}");
            let ticks = begun + length(1000);
            let played = play(started, (71, ticks), Trouble::default(), &[]);
            undisturbed(&played);
            assert_eq!(played.playing.len(), table.people, "nobody left");
            assert!(played.compared > length(1000) / 8, "compared {}", played.compared);
        }
    }
}

/// The larger parties of the user's own NeoEE games: of the saves with three people, four and so
/// on, the smallest file of each meets over the original's file and plays on in step, everyone
/// on the player of their name. Files are named by their place in the folder, since their names
/// can hold people's. Skipped without the user's saves.
#[test]
fn larger_parties_of_neoee_saves_play_on() {
    let folder = here().join("game/saves/original");
    let Ok(listed) = std::fs::read_dir(&folder) else {
        eprintln!("SKIPPED: no saves");
        return;
    };
    if !data() {
        return;
    }
    let mut files: Vec<_> = listed.map(|e| e.unwrap().path()).collect();
    files.retain(|f| f.extension().is_some_and(|e| e == "ees"));
    files.sort();
    let mut smallest: BTreeMap<usize, (u64, usize)> = BTreeMap::new();
    for (at, file) in files.iter().enumerate() {
        let names = people_of(file);
        let distinct: BTreeSet<&String> = names.iter().collect();
        if names.len() < 3 || distinct.len() < names.len() {
            continue;
        }
        let entry = (std::fs::metadata(file).unwrap().len(), at);
        let kept = smallest.entry(names.len()).or_insert(entry);
        *kept = entry.min(*kept);
    }
    eprintln!("people, and the file's size and place: {smallest:?}");
    for (people, (_, at)) in smallest {
        let (save, names) = (files[at].clone(), people_of(&files[at]));
        let table = Table { people, save: Some(save), names, ..Table::default() };
        let Some(started) = meet(&table) else { return };
        let own: Vec<u8> = started.iter().map(|s| s.own).collect();
        assert_eq!(people_of(&files[at]), sorted_by(&table.names, &own), "file {at}: by name");
        let begun = Machine::of(&started[0]).sim.world().unwrap().tick();
        eprintln!("file {at}: {people} people from tick {begun}");
        let played = play(started, (74, begun + length(400)), Trouble::default(), &[]);
        undisturbed(&played);
        assert_eq!(played.playing.len(), people, "file {at}: nobody left");
    }
}
