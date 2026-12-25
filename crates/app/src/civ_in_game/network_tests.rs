//! The person's civilization request over the original's protocol (message 0x7e), and what an
//! in-game screen does to a hosted game by how many people play it: the app's own peers on
//! loopback, at free ports. Skipped without the user's lobby scripts and game data.

use super::{frame, open, shows};
use crate::hud::{CHAT_LOG_FORM, OPTIONS_FORM};
use crate::network_pause;
use crate::select::Selection;
use crate::session::Session;
use crate::won::game::{Build, Started};
use crate::won::lan::tests::{side, start_alone, start_both};
use crate::won::peer::Peer;
use game::world::World;

/// How long a step of the game may take on the wall's clock.
const WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Longer than a turn's granted ticks take to run.
const TURN: std::time::Duration = std::time::Duration::from_millis(500);

/// Whether the user's data is there for the rooms and their maps.
fn data() -> bool {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let found = root.join("game/data/db").exists() && root.join("game/data/civilizations").exists();
    if !found {
        eprintln!("no game data; skipping");
    }
    found
}

/// A peer's person and session, over the game the room started, with the premade civilizations
/// the host checks a request against, as the game opens them.
fn peer(started: Started) -> (Selection, Session) {
    let mut selection = Selection::new(started.own);
    selection.outbox = Some(Vec::new());
    let mut session = Session::new();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let table = std::fs::read(root.join("game/data/db/dbpremadecivs.dat")).unwrap();
    let mut playing = crate::won::playing::Playing::new(started, (0, 0));
    playing.set_premades(game::civilization_request::PremadeTable::load(&table).unwrap());
    playing.set_refusal("'%s' has '%s', not '%s's".to_owned());
    session.network = Some(Peer::original(playing));
    assert!(session.network.as_ref().is_some_and(|p| !p.over), "a game in play");
    (selection, session)
}

/// One frame of a peer as the game plays it: the pause's watch, the network, the builder's.
fn step(world: &mut World<'_>, (selection, session): &mut (Selection, Session)) {
    network_pause::frame(session, world.over());
    let actions = selection.outbox.as_mut().map(std::mem::take).unwrap_or_default();
    let person = selection.player;
    crate::triggers::advance_networked(world, (None, None), (person, session), &actions).unwrap();
    frame(world, None, (selection, session));
}

/// Opens the predefined civilizations over the game, chooses the second and presses OK; the
/// frame after sends the request.
fn choose(world: &mut World<'_>, (selection, session): &mut (Selection, Session)) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    assert!(open(&root, world, (selection.player, session)), "the form opens");
    {
        let folder = crate::predefined_civ::folder(&root);
        let mut flow = session.civ.flow.borrow_mut();
        let tools = &mut flow.as_mut().unwrap().menus.tools;
        let (catalog, screen) = (tools.catalog.as_ref(), tools.predefined.as_mut());
        screen.unwrap().select(1, (catalog.unwrap(), &folder)).unwrap();
    }
    super::tests::press(crate::predefined_civ::OK, world, (selection, session));
    assert!(!shows(session.open), "closed");
}

fn paused(peer: &(Selection, Session)) -> bool {
    peer.1.network.as_ref().is_some_and(Peer::paused)
}

/// The joiner chooses a predefined civilization, then the host does: each request goes to the
/// host as a 0x7e (nothing is bought as it is sent), whose answer, a 0x7f for everyone, buys it
/// in both worlds, which keep one checksum. With two people playing the options form does not
/// pause the host's game, the save screen does, for both, and its closing lets it go on
/// (0052f7f6, 005d663f, 0064dcbf).
#[test]
fn a_request_over_the_network_buys_on_every_peer() {
    if !data() {
        return;
    }
    let Some((hosted, joined)) = start_both((800, 600)) else { return };
    let Build::Random(settings) = &hosted.build else { panic!("a random map") };
    let (mut host_side, mut guest_side) = (side(settings), side(settings));
    host_side.sim.set_custom_civilizations(false);
    guest_side.sim.set_custom_civilizations(false);
    let mut worlds = (host_side.sim.world().unwrap(), guest_side.sim.world().unwrap());
    let (mut host, mut guest) = (peer(hosted), peer(joined));
    let until = |worlds: &mut (Box<World<'_>>, Box<World<'_>>),
                 peers: (&mut (Selection, Session), &mut (Selection, Session)),
                 done: &dyn Fn(&World<'_>, &World<'_>, bool) -> bool| {
        let since = std::time::Instant::now();
        while since.elapsed() < WAIT {
            step(&mut worlds.0, peers.0);
            step(&mut worlds.1, peers.1);
            let both = paused(peers.0) && paused(peers.1);
            if done(&worlds.0, &worlds.1, both) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let ticks = (worlds.0.tick(), worlds.1.tick());
        let bought = [1, 2].map(|p| worlds.0.civilizations().bought(p));
        panic!("ticks {ticks:?}, bought {bought:?}, paused {}", paused(peers.0));
    };
    until(&mut worlds, (&mut host, &mut guest), &|h, g, _| h.tick() > 40 && g.tick() > 40);
    choose(&mut worlds.1, &mut guest);
    assert!(!worlds.1.civilizations().bought(2), "sent to the host, not bought at once");
    assert!(guest.0.outbox.as_ref().is_some_and(Vec::is_empty), "a message, not an order");
    until(&mut worlds, (&mut host, &mut guest), &|h, g, _| {
        h.civilizations().bought(2) && g.civilizations().bought(2)
    });
    assert!(!worlds.0.civilizations().bought(1), "the joiner's alone");
    choose(&mut worlds.0, &mut host);
    until(&mut worlds, (&mut host, &mut guest), &|h, g, _| {
        h.civilizations().bought(1) && g.civilizations().bought(1)
    });
    let powers = |w: &World<'_>, p: u8| w.civilizations().record(p).powers().to_vec();
    for player in [1, 2] {
        assert!(powers(&worlds.0, player).len() > 3, "its bonuses");
        assert_eq!(powers(&worlds.0, player), powers(&worlds.1, player), "on both peers");
    }
    assert!(!guest.1.labels.get(&2).unwrap().1.is_empty(), "its name");
    // The options form leaves two people's game running; the save screen stops it.
    host.1.open = Some(OPTIONS_FORM);
    let from = worlds.0.tick();
    until(&mut worlds, (&mut host, &mut guest), &|h, _, both| {
        assert!(!both, "no pause under the options form");
        h.tick() > from + 20
    });
    host.1.open = Some(crate::saves::SAVE_FORM);
    until(&mut worlds, (&mut host, &mut guest), &|_, _, both| both);
    host.1.open = None;
    let held = worlds.0.tick();
    until(&mut worlds, (&mut host, &mut guest), &|h, g, _| {
        h.tick() > held + 10 && g.tick() == h.tick()
    });
    let counters = game::parity::OriginalCounters::default();
    let sums = (worlds.0.original_checksum(counters), worlds.1.original_checksum(counters));
    assert_eq!(sums.0, sums.1, "the same state");
}

/// A game one person hosts with nobody in it is not a multiplayer session (004bee57: the count
/// of people is not above 1): the options form pauses it and offers Restart Game, its closing
/// lets it go on, the chat log pauses it too, and the person's request is answered by their own
/// server.
#[test]
fn a_game_hosted_for_one_person_pauses_under_its_screens() {
    if !data() {
        return;
    }
    let Some(started) = start_alone((800, 600)) else { return };
    let Build::Random(settings) = &started.build else { panic!("a random map") };
    let mut side = side(settings);
    side.sim.set_custom_civilizations(false);
    let mut world = side.sim.world().unwrap();
    let mut host = peer(started);
    let until = |world: &mut World<'_>,
                 host: &mut (Selection, Session),
                 done: &dyn Fn(&World<'_>, bool) -> bool| {
        let since = std::time::Instant::now();
        while since.elapsed() < WAIT {
            step(world, host);
            if done(world, paused(host)) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("not reached: tick {}", world.tick());
    };
    until(&mut world, &mut host, &|w, _| w.tick() > 20);
    assert!(!crate::briefing::multiplayer(&host.1), "one person");
    assert!(crate::briefing::options_hidden(&host.1).is_empty(), "every button");
    for form in [OPTIONS_FORM, CHAT_LOG_FORM] {
        host.1.open = Some(form);
        until(&mut world, &mut host, &|_, paused| paused);
        // The ticks the server granted before it paused are still run, at their rate
        // (`Playing::run_owed`), a turn's at most; then none.
        let (since, at) = (std::time::Instant::now(), world.tick());
        while since.elapsed() < TURN {
            step(&mut world, &mut host);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(world.tick() <= at + 10, "no more than was granted");
        let held = world.tick();
        for _ in 0..100 {
            step(&mut world, &mut host);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(world.tick(), held, "the world stands still under form {form}");
        host.1.open = None;
        until(&mut world, &mut host, &|w, paused| !paused && w.tick() > held + 5);
    }
    // A screen closed before the server's pause stands: the pause ends once it does.
    host.1.open = Some(OPTIONS_FORM);
    step(&mut world, &mut host);
    host.1.open = None;
    let held = world.tick();
    until(&mut world, &mut host, &|w, paused| !paused && w.tick() > held + 20);
    choose(&mut world, &mut host);
    until(&mut world, &mut host, &|w, _| w.civilizations().bought(1)); // A second request is refused, and the host says so on the chat log.
    let network = host.1.network.as_mut().expect("hosting");
    network.request_civilization(&[], b"Again");
    let until_said = std::time::Instant::now();
    let said = |peer: &(Selection, Session)| {
        peer.1
            .said
            .entries()
            .iter()
            .any(|(_, line)| line.ends_with("'Host' has 'Again', not 'Host's"))
    };
    while !said(&host) && until_said.elapsed() < WAIT {
        step(&mut world, &mut host);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(said(&host), "{:?}", host.1.said.entries());
}
