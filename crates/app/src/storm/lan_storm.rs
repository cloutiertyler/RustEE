//! Two people's LAN game in a storm: they meet in the app's own room and each plays through the
//! program's own frame on a thread of its own, over loopback, with storms of their own.

#![cfg(test)]

use super::step::Step;
use super::{Storm, options};
use crate::won::game::Started;
use crate::won::lan::LanSession;
use crate::won::lan::party_tests::{Table, meet};
use lockstep::original_room as room;
use std::collections::VecDeque;
use std::io::Write;
use std::path::Path;
use std::rc::Rc;

/// Plays the LAN game a room started, recorded to `tape`.
pub fn play_started(started: Started, storm: &Rc<Storm>, tape: Option<String>) {
    let mut options = options(&started.arguments(), storm).expect("the room's arguments");
    options.won = Some(started.scenario_start().expect("the game's file").0);
    options.people = Some(started.people);
    options.table.clone_from(&started.table);
    options.tape = tape.map(|path| (true, path));
    match crate::play(&options, Some(started)) {
        Ok(_) => {}
        Err(error) => println!("storm: {error}"),
    }
}

/// The room's options of a party's game: any map type, the smaller sizes, mostly late epochs
/// and full stockpiles at the fastest speed, so that armies grow and fight soon.
fn room(random: &mut super::Random) -> Vec<(u8, i32)> {
    let types = crate::skirmish::map_types(Path::new(".")).len();
    let mut below = |count: u32| i32::try_from(random.below(count)).expect("a list's entry");
    let types = u32::try_from(types).expect("a list");
    vec![
        (room::MAP_SIZE, below(3)),
        (room::MAP_TYPE, below(types)),
        (room::RESOURCES, below(5)),
        (room::STARTING_EPOCH, below(13)),
        (room::DIFFICULTY, below(3)),
        (room::SPEED, 3 - below(5) / 4),
        (room::UNIT_LIMIT, 5 - below(4)),
        (room::WONDERS, below(3)),
        (room::REVEAL_MAP, below(2)),
        (room::VICTORY, below(2)),
    ]
}

/// The two to four people of a room, with some computer players, play a random map each in a
/// storm; each has an army from the first tick (the same in every world), and they leave one
/// after another, by the options form or by ending the program.
pub fn run((seed, frames): (u64, u64), random: &mut super::Random, log: Option<&Path>) {
    let people = 2 + random.below(3) as usize;
    let people = super::asked("PEOPLE").map_or(people, |n| n.parse().expect("a number"));
    let stay = super::leaving::anyone();
    let clash = super::asked("CLASH").is_some();
    let computers = random.below(4) as usize;
    let table = Table { people, computers, options: room(random), ..Table::default() };
    let army = random.chance(75).then(|| random.below(1 << 30));
    let army = if clash { army.or(Some(1)).map(Step::Clash) } else { army.map(Step::Army) };
    println!("storm: {people} people, {computers} computers, {:?}, army {army:?}", table.options);
    let started = meet(&table).expect("the lobby's scripts");
    let running: Vec<_> = started
        .into_iter()
        .enumerate()
        .map(|(at, started)| {
            let share = u64::from(random.between(40, 100).unsigned_abs());
            // Who stays plays the whole storm, so that the one who leaves on purpose is first.
            let frames = if stay { frames } else { frames * share / 100 };
            let tape = log.map(|l| l.with_extension(format!("{at}.replay")));
            let tape = tape.map(|path| path.to_string_lossy().into_owned());
            let log = log.map(|l| l.with_extension(format!("{at}.trace")));
            std::thread::spawn(move || {
                let storm =
                    Storm::new(seed * 16 + at as u64, frames, log.as_deref(), None).linked();
                storm.start_with(army);
                storm.means_to(super::leaving::asked(at));
                super::alike::watch(at);
                play_started(started, &storm, tape);
                println!("{}", storm.report());
            })
        })
        .collect();
    for person in running {
        person.join().expect("a person's game");
    }
}

/// The LAN screens of two to four people in one process: each has gestures of its own, they
/// host, find and join each other's games, and one who logs out or whose game starts comes back
/// anew.
pub fn rooms((seed, frames): (u64, u64), random: &mut super::Random, log: Option<&Path>) {
    let here = Path::new(".");
    let mut ports = lan::Ports::ANY;
    let open = |at: usize, ports: lan::Ports| {
        let size = crate::display::frame();
        LanSession::open_on(here, (&format!("P{at}"), size), ports).expect("the lobby's scripts")
    };
    let mut host = open(0, ports);
    let _ = host.storm_places();
    ports = host.storm_host();
    let mut all = vec![host];
    all.extend((1..2 + random.below(3) as usize).map(|at| open(at, ports)));
    let mut waiting: Vec<VecDeque<Vec<Step>>> = all.iter().map(|_| VecDeque::new()).collect();
    let mut log = log.map(|path| std::fs::File::create(path).expect("a trace to write"));
    let mut random = super::Random::new(seed);
    let mut port = lockstep::original::GAME_PORT;
    let (mut events, mut joined, mut began, mut closed) = (0u64, 0u32, 0u32, 0u32);
    for frame in 0..frames {
        for at in 0..all.len() {
            let controls = all[at].storm_places();
            if at > 0 && random.chance(2) {
                joined += u32::from(all[at].storm_join());
            }
            if waiting[at].is_empty() {
                let seen = super::Seen { form: Some(-1), controls, ..super::Seen::default() };
                waiting[at].extend(super::gestures::next(&mut random, &seen, true).1);
            }
            let steps = waiting[at].pop_front().unwrap_or_default();
            if let Some(log) = log.as_mut() {
                writeln!(log, "{at}|{}", super::step::line(&steps)).expect("the trace written");
            }
            for step in &steps {
                if let Step::Size(width, height) = *step {
                    crate::display::set_frame((width, height));
                }
            }
            let input: Vec<platform::Event> = steps.iter().filter_map(Step::event).collect();
            events += steps.len() as u64;
            let size = crate::display::frame();
            all[at].frame(&input, size);
            if frame % 8 == 0 {
                let mut pixels = super::blank();
                all[at].present(&mut view::interface::Canvas::new(&mut pixels), size);
            }
            port = all[at].storm_game_port().unwrap_or(port);
            all.iter_mut().for_each(|s| s.storm_hear_port(port));
            let (out, started) = (all[at].take_closed(), all[at].take_started().is_some());
            (closed, began) = (closed + u32::from(out), began + u32::from(started));
            if out || started {
                all[at] = open(at, ports);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    println!(
        "storm: {events} events, {frames} frames, {} people, {joined} joins, {began} starts, \
         {closed} left the lobby",
        all.len()
    );
}
