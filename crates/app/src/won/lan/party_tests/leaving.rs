//! A person leaves a LAN game for the statistics with a clock that has really run, by Exit in
//! play, after giving up, or once the game is over for them, while the others play on; and the
//! people left once the host has changed leave too.

use super::*;
use crate::session::Session;
use lockstep::original_room as room;
use std::time::{Duration, Instant};

/// What comes before the person's Exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Before {
    Playing,
    /// They gave up, and watched on.
    Resigned,
    /// The game was over for them: dropped, voted out, or the host or the connection lost.
    /// Each leaves the peer in the session, its game over (`Note::ends`).
    Removed,
}

/// How many ticks are played before the person leaves, and by the others after.
const PLAYED: u32 = 120;
const PLAYED_ON: u32 = 200;

/// A frame of person `at`'s program: the session's clock, then the frame's ticks as
/// `crate::advance_ticks` runs them.
fn frame(world: &mut World<'_>, session: &mut Session, person: u8, actions: &[Action]) {
    let played = session.tick();
    if let Some(peer) = session.network.as_mut() {
        peer.playing().pass(5, false);
        crate::triggers::advance_networked(world, (None, None), (person, session), actions)
    } else {
        crate::triggers::advance(world, (None, None), played, (person, session))
    }
    .unwrap();
}

/// Whether the ticks, 50 ms each on the presentation's clock, are ahead of the time played.
fn ahead(world: &World<'_>, session: &Session) -> bool {
    session.played_before().is_some_and(|played| {
        Duration::from_millis(u64::from(world.tick()) * 50) > played + Duration::from_millis(500)
    })
}

/// The people of `table` play, resumed when it has a save; person `leaver` leaves as `before`
/// says and reads the statistics while the others play on, all alike and nobody else removed.
/// Returns the lines each person's log showed.
fn leaves(leaver: usize, table: &Table, before: Before) -> Vec<Vec<String>> {
    let started = meet(table).expect("the lobby's scripts");
    let resumed = table.save.is_some();
    let people: Vec<u8> = started.iter().map(|s| s.own).collect();
    let mut machines: Vec<Machine> = started.iter().map(Machine::of).collect();
    for (machine, started) in machines.iter_mut().zip(&started) {
        machine.options.table.clone_from(&started.table);
        machine.options.sitting.clone_from(&started.sitting);
    }
    let (mut worlds, mut sessions) = (Vec::new(), Vec::new());
    for Machine { options, sim, .. } in &mut machines {
        let (mut world, mut session) = (sim.world().unwrap(), Session::new());
        if let Some(resumed) = crate::resume_table(options, Some(&mut world)).unwrap() {
            resumed.take_up(&mut session);
        }
        worlds.push(world);
        sessions.push(session);
    }
    let loaded = worlds[0].tick();
    assert_eq!(resumed, loaded > 0, "from its save");
    let peers = peers_of(started, &worlds, Trouble::default(), 71);
    for (session, peer) in sessions.iter_mut().zip(peers) {
        session.network = peer;
        // A frame is 5 ms played however slow the machine is, so a fast game's ticks run ahead.
        session.fixed_frame = Some(5_000_000);
    }
    let mut selection = crate::select::Selection::new(people[leaver]);
    selection.outbox = Some(Vec::new());
    let mut seen: BTreeMap<u32, u32> = BTreeMap::new();
    let (mut left, mut resigned, mut until) = (None, false, u32::MAX);
    let begun = Instant::now();
    while (0..3).any(|at| at != leaver && worlds[at].tick() < until) {
        let ticks: Vec<u32> = worlds.iter().map(|w| w.tick()).collect();
        assert!(begun.elapsed().as_secs() < 240, "stuck at {ticks:?}, left {left:?}");
        for at in 0..3 {
            let (world, session) = (&mut worlds[at], &mut sessions[at]);
            let gives_up = at == leaver
                && before == Before::Resigned
                && !resigned
                && world.tick() >= loaded + PLAYED / 2;
            resigned |= gives_up;
            let actions: &[Action] = if gives_up { &[Action::Concede] } else { &[] };
            let tick = world.tick();
            frame(world, session, people[at], actions);
            if world.tick() != tick {
                let counters = OriginalCounters::default();
                let sum = world.original_checksum(counters);
                let tick = world.tick();
                assert_eq!(*seen.entry(tick).or_insert(sum), sum, "peer {at} at tick {tick}");
            }
        }
        let (world, session) = (&mut worlds[leaver], &mut sessions[leaver]);
        if let Some((tick, shown)) = left {
            assert_eq!(world.tick(), tick, "nothing runs behind the statistics");
            assert_eq!(session.presentation.now_ms(), shown, "nor does their clock go back");
        } else if world.tick() >= loaded + PLAYED {
            assert_eq!(world.player(people[leaver]).unwrap().defeated, resigned, "given up");
            if before == Before::Removed {
                session.network.as_mut().unwrap().over = true;
                let shown = session.presentation.now_ms();
                (0..20).for_each(|_| frame(world, session, people[leaver], &[]));
                assert_eq!(session.presentation.now_ms(), shown, "the clock stands");
            }
            let shown = session.presentation.now_ms();
            session.tick();
            assert_eq!(shown, u64::from(world.tick()) * 50, "50 ms a tick");
            assert!(!resumed || ahead(world, session), "a save's ticks, and nothing played");
            assert!(crate::presentation::leave_for_summary(world, &mut selection, session));
            assert!(session.network.is_none() && session.record.is_some(), "left, then counted");
            left = Some((world.tick(), shown));
            until = world.tick() + PLAYED_ON;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    for at in (0..3).filter(|at| *at != leaver) {
        let peer = sessions[at].network.as_ref().expect("in the game");
        assert!(!peer.over, "peer {at} plays on");
        assert!(sessions[at].message.is_none(), "peer {at} is told nothing in a box");
    }
    sessions.iter().map(|s| s.chat_log.texts()).collect()
}

/// Three people at the room's `speed`, its own choice when none.
fn at_speed(speed: Option<i32>) -> Table {
    let options = speed.map(|speed| (room::SPEED, speed)).into_iter().collect();
    Table { people: 3, options, ..Table::default() }
}

/// A guest leaves, then in another game the host, whose place another takes: the others hear of
/// it and play on, at the speed the room opens with and at the fastest.
#[test]
fn a_guest_and_the_host_leave() {
    if !data() {
        return;
    }
    for speed in [None, Some(3)] {
        let guest = leaves(1, &at_speed(speed), Before::Playing);
        println!("the guest left: {guest:?}");
        assert!([0, 2].iter().all(|at| !guest[*at].is_empty()), "told: {guest:?}");
        let host = leaves(0, &at_speed(speed), Before::Playing);
        println!("the host left: {host:?}");
        assert!([1, 2].iter().all(|at| !host[*at].is_empty()), "told: {host:?}");
    }
}

/// The same over a save, whose ticks are far ahead of what this evening has played: the
/// statistics' first frame once set the presentation's clock back to that and ended the program
/// of whoever left (2026-12-22).
#[test]
fn a_guest_and_the_host_leave_a_resumed_game() {
    if !data() {
        return;
    }
    let table = at_speed(None);
    let first =
        play(meet(&table).unwrap(), (73, 840), Trouble::default(), &[(800, Happening::Save)]);
    let again = Table { save: Some(first.saves[0][0].clone()), ..table };
    leaves(1, &again, Before::Playing);
    leaves(0, &again, Before::Playing);
}

/// A person gives up, watches on, and then leaves; and one leaves whose game is over
/// ([`Before::Removed`]).
#[test]
fn a_person_out_of_the_game_leaves() {
    if !data() {
        return;
    }
    leaves(2, &at_speed(None), Before::Resigned);
    leaves(2, &at_speed(None), Before::Removed);
}

/// Exit is refused while the host changes and no longer: the host leaves, and until the new
/// host's restart runs nobody can (`EEMGameRestarting::Execute` 004b6af8); then a person gives up
/// and watches on, the new host exits in its turn, and the last person hosts the game on and may
/// exit as well. Everyone still playing stays alike throughout. Exit was once refused for the
/// rest of the game (2026-12-22). Closing the window drops the peer, as Exit's Yes does.
#[test]
fn those_left_by_the_host_can_leave_too() {
    if !data() {
        return;
    }
    let started = meet(&at_speed(None)).unwrap();
    let people: Vec<u8> = started.iter().map(|s| s.own).collect();
    let mut machines: Vec<Machine> = started.iter().map(Machine::of).collect();
    let mut worlds: Vec<_> = machines.iter_mut().map(|m| m.sim.world().unwrap()).collect();
    let mut sessions: Vec<Session> = worlds.iter().map(|_| Session::new()).collect();
    for (session, peer) in
        sessions.iter_mut().zip(peers_of(started, &worlds, Trouble::default(), 72))
    {
        (session.network, session.fixed_frame) = (peer, Some(5_000_000));
    }
    let refused = |session: &Session| session.network.as_ref().is_some_and(Peer::exit_refused);
    let mut seen: BTreeMap<u32, u32> = BTreeMap::new();
    let (mut gone, mut gave_up, mut refusals) = (0, false, [[0u32; 3]; 2]);
    let (mut next, begun) = (PLAYED, Instant::now());
    while gone < 2 || worlds[2].tick() < next || refused(&sessions[2]) {
        let ticks: Vec<u32> = worlds.iter().map(|w| w.tick()).collect();
        assert!(begun.elapsed().as_secs() < 240, "stuck at {ticks:?}, {gone} gone");
        for at in gone..3 {
            let gives_up = at == 2 && gone == 1 && !gave_up && worlds[at].tick() + 60 >= next;
            gave_up |= gives_up;
            let actions: &[Action] = if gives_up { &[Action::Concede] } else { &[] };
            let before = worlds[at].tick();
            frame(&mut worlds[at], &mut sessions[at], people[at], actions);
            if gone > 0 {
                refusals[gone - 1][at] += u32::from(refused(&sessions[at]));
            }
            if worlds[at].tick() != before {
                let counters = OriginalCounters::default();
                let (tick, sum) = (worlds[at].tick(), worlds[at].original_checksum(counters));
                assert_eq!(*seen.entry(tick).or_insert(sum), sum, "peer {at} at tick {tick}");
            }
        }
        let ready = (gone..3).all(|at| worlds[at].tick() >= next && !refused(&sessions[at]));
        if gone < 2 && ready {
            let mut selection = crate::select::Selection::new(people[gone]);
            let (world, session) = (&mut worlds[gone], &mut sessions[gone]);
            assert!(crate::presentation::leave_for_summary(world, &mut selection, session));
            next = worlds[2].tick() + PLAYED_ON;
            gone += 1;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    println!("frames Exit was refused: {refusals:?}");
    assert!(refusals[0][1] > 0 && refusals[0][2] > 0, "while the host changed: {refusals:?}");
    assert!(refusals[1][2] > 0, "and again: {refusals:?}");
    assert!(worlds[2].player(people[2]).unwrap().defeated, "it gave up and watched on");
    assert!(!sessions[2].network.as_ref().unwrap().over, "the last one's game goes on");
}
