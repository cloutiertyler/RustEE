//! A LAN game's start while one machine is slower to load than another.

use super::person::Person;
use super::*;
use crate::hud::Dressing;

/// Two people start a game, and one's machine takes ten seconds longer to load. The host grants
/// no tick before everybody has loaded, so its world stands at its first tick all that time;
/// then both worlds go at the game's own pace from there, the ten seconds never played out on
/// either.
#[test]
fn a_slow_load_is_waited_for_and_never_played_out() {
    if !data() {
        return;
    }
    let table = Table { people: 2, ..Table::default() };
    let Some(started) = meet(&table) else { return };
    let mut machines: Vec<Machine> = started.iter().map(Machine::of).collect();
    let mut worlds: Vec<_> = machines.iter_mut().map(|m| m.sim.world().unwrap()).collect();
    let first = worlds[0].tick();
    assert_eq!(worlds[1].tick(), first, "one start");
    let terrain = [[0u8; 3]];
    let panels = crate::hud::Hud::load(&here(), crate::hud::IN_GAME_FORM).unwrap();
    let dressing = Dressing::new(Some(panels), &terrain, &[]);
    let bank = Vec::new();
    let seats = started.into_iter().zip(&worlds);
    let mut people: Vec<Person<'_>> = seats.map(|(s, w)| Person::of(s, w, &bank)).collect();
    // The host alone, ten seconds by the told clock.
    for _ in 0..10_000 / FRAME_MS {
        people[0].frame(&[], &dressing, &mut worlds[0], None);
        assert_eq!(worlds[0].tick(), first, "nobody plays before everybody has loaded");
    }
    // Two communications ticks of seven, as the host first grants.
    let ahead = 14;
    let (mut frame, mut began) = (0, None);
    while worlds.iter().any(|w| w.tick() < first + 100) {
        frame += 1;
        assert!(frame < 4000, "at {:?}", [worlds[0].tick(), worlds[1].tick()]);
        for (person, world) in people.iter_mut().zip(&mut worlds) {
            person.frame(&[], &dressing, world, None);
            let played = world.tick() - first;
            if played == 0 {
                continue;
            }
            // Twenty ticks a second from the first, and what the host grants ahead. (On the told
            // clock a peer runs what it is granted at once; `won::playing::owed` paces a real one.)
            let (began, since) = *began.get_or_insert((frame, std::time::Instant::now()));
            let passed = since.elapsed().as_millis() + u128::from((frame - began) * FRAME_MS);
            assert!(u128::from(played) <= passed / 50 + ahead, "{played} ticks in {passed} ms");
        }
    }
    eprintln!("the first tick in frame {:?}, a hundred in {frame}", began.map(|b| b.0));
}

/// Plays a two-person game until the joiner has heard it start and, if `granted`, been granted a
/// physics tick, then cuts the host off and plays the joiner on alone past the silence limit, or,
/// if `removed`, has a tick tell the joiner that its host is out.
/// What the joiner was told from the cut on, whether its game ended, and the ticks it played.
fn joiner_without_a_host(granted: bool, removed: bool) -> Option<(Vec<Note>, bool, u32)> {
    let started = meet(&Table { people: 2, ..Table::default() })?;
    let mut machines: Vec<Machine> = started.iter().map(Machine::of).collect();
    let mut worlds: Vec<_> = machines.iter_mut().map(|m| m.sim.world().unwrap()).collect();
    let first = worlds[1].tick();
    let mut peers = peers_of(started, &worlds, Trouble::default(), 9);
    let mut frame = 0u32;
    let mut step = |peers: &mut [Option<Peer>], worlds: &mut [Box<World<'_>>], at: usize| {
        frame += 1;
        let peer = peers[at].as_mut().unwrap();
        peer.playing().pass(FRAME_MS, false);
        peer.step(u64::from(frame * FRAME_MS), (&mut worlds[at], &mut ()), (&[], &[]))
    };
    let mut frames = 0;
    while peers[1].as_mut().unwrap().playing().guest_began() != (true, granted) {
        frames += 1;
        assert!(frames < 4000, "the game starts");
        for at in 0..2 {
            assert!(!step(&mut peers, &mut worlds, at).iter().any(Note::ends), "peer {at}");
        }
    }
    let mut notes = Vec::new();
    if removed {
        let (notes, over, electing) = peers[1].as_mut().unwrap().playing().host_removed();
        assert_eq!(over, notes.iter().any(Note::ends), "over as it is told so");
        assert_ne!(over, electing, "the game ends or somebody is elected");
        return Some((notes, over, worlds[1].tick() - first));
    }
    for _ in 0..120_000 / FRAME_MS {
        notes.extend(step(&mut peers, &mut worlds, 1));
    }
    let over = peers[1].as_ref().unwrap().over;
    assert_eq!(over, notes.iter().any(Note::ends), "over as it is told so");
    Some((notes, over, worlds[1].tick() - first))
}

/// A host lost after the game's start (0x2d) but before it granted a physics tick leaves no game
/// to take over: the joiner is told in the lobby's words and its game ends (`HandleConnectionLost`
/// 004b0b74 with no tick granted). One lost just after the first tick is replaced: the joiner
/// elects itself and plays on.
#[test]
fn a_host_lost_before_the_first_tick_ends_the_game_and_after_it_is_replaced() {
    if !data() {
        return;
    }
    let Some((notes, over, played)) = joiner_without_a_host(false, false) else { return };
    assert!(over, "no game: {notes:?}");
    assert!(matches!(notes.last(), Some(Note::Dissolved(_) | Note::Dismissed { .. })), "{notes:?}");
    assert!(elected(&notes).is_empty(), "nobody elected: {notes:?}");
    assert_eq!(played, 0, "nothing granted");
    let Some((notes, over, played)) = joiner_without_a_host(true, false) else { return };
    assert!(!over, "the game goes on: {notes:?}");
    assert!(matches!(elected(&notes).last(), Some(Some(_))), "elected: {notes:?}");
    assert!(played > 100, "played on alone: {played}");
}

/// The same when the host's own removal (0x2b, 0xfe) is what tells the joiner: `OnPlayerDropped`
/// (004b02fc) goes on to `HandleConnectionLost` (004b0b74) at once, which ends a game with no tick
/// granted and otherwise has a new host elected.
#[test]
fn a_host_removed_before_the_first_tick_ends_the_game_and_after_it_is_replaced() {
    if !data() {
        return;
    }
    let Some((notes, over, played)) = joiner_without_a_host(false, true) else { return };
    assert!(over, "no game: {notes:?}");
    assert!(matches!(notes[0], Note::HostRemoved { .. }), "the removal first: {notes:?}");
    assert!(matches!(notes.last(), Some(Note::Dissolved(_) | Note::Dismissed { .. })), "{notes:?}");
    assert_eq!(played, 0, "nothing granted");
    let Some((notes, over, _)) = joiner_without_a_host(true, true) else { return };
    assert!(!over, "the game goes on: {notes:?}");
}
