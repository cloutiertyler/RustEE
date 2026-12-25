//! A storm of input: a whole game (or the menus, or two people's LAN game) driven with no
//! window by seeded random clicks, drags, keys and typing, to find what panics before a person
//! does. The events go through the program's own frame (`crate::play`), the one the window
//! feeds, so nothing the interface does with them is left out; between them the storm looks at
//! what the frame showed ([`seen::Seen`]) and aims at it: the units, the panel's squares, the
//! open form's controls, the ground and the map's edges.
//!
//! One seed gives one trace, a line a frame ([`step`]), written as it is played, so that a crash
//! leaves its trace behind. A trace plays back, and [`shrink`] cuts it to the frames that still
//! crash.
//!
//! Each storm runs in a process of its own ([`child`]), in a copy of the person's `game` folder
//! made in the temporary folder (`folder`): what it saves, deletes and sets stays there.
//!
//! - `EE_STORM_SEEDS=FIRST-LAST`, `EE_STORM_FRAMES=N`, `EE_STORM_KIND=game|scenario|menus|lan|room`
//!   and `EE_STORM_JOBS=N` set the long run ([`long`], an ignored test); each trace that crashed
//!   is kept in `EE_STORM_KEEP` (the temporary folder by default) with what the run printed.
//! - `EE_STORM_PEOPLE`, `EE_STORM_LEAVES`, `EE_STORM_SAVES` and `EE_STORM_CLASH` have people of
//!   a LAN game leave and save on purpose ([`leaving`]).
//! - `EE_STORM_TRACE=FILE` with `EE_STORM_KIND` and `EE_STORM_SEEDS` is what [`shrink`] cuts.

#![cfg(test)]

pub mod alike;
mod cases;
mod folder;
mod gestures;
mod lan_storm;
mod leaving;
mod random;
mod seen;
mod step;

use random::Random;
use seen::Seen;
pub use seen::Shown;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use step::Step;

/// What a storm plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A random map with computer players, its settings from the seed.
    Game,
    /// A campaign's scenario, its briefing first.
    Scenario,
    /// The menus, and what they start.
    Menus,
    /// A game two to four people started in a LAN room.
    Lan,
    /// The LAN screens of two to four people, their rooms, joining and leaving.
    Room,
}

impl Kind {
    const ALL: [(&str, Kind); 5] = [
        ("game", Kind::Game),
        ("scenario", Kind::Scenario),
        ("menus", Kind::Menus),
        ("lan", Kind::Lan),
        ("room", Kind::Room),
    ];

    fn name(self) -> &'static str {
        let found = Kind::ALL.iter().find(|(_, kind)| *kind == self);
        found.expect("every kind is named").0
    }

    fn named(name: &str) -> Option<Kind> {
        Kind::ALL.iter().find(|(n, _)| *n == name).map(|(_, kind)| *kind)
    }
}

/// What a storm did, for its report.
#[derive(Debug, Default)]
struct Tally {
    events: u64,
    frames: u64,
    games: u32,
    /// The classes of the units selected, the forms opened, the squares and orders pressed.
    classes: BTreeSet<u16>,
    forms: BTreeSet<i32>,
    gestures: BTreeMap<&'static str, u32>,
}

/// One person's storm: where its frames come from, and what the last one showed.
#[derive(Debug)]
struct State {
    random: Random,
    /// The frames asked for and not yet played.
    waiting: VecDeque<Vec<Step>>,
    /// A trace played back, instead of the seed's.
    trace: Option<VecDeque<Vec<Step>>>,
    /// Where the trace is written, a line a frame.
    log: Option<std::fs::File>,
    /// The frames left to play.
    left: u64,
    seen: Seen,
    /// What the frame being played does to the world itself.
    befalls: Vec<Step>,
    tally: Tally,
    /// Steps on the world are left out: a LAN game's worlds must stay one.
    linked: bool,
    /// What the person does on purpose, if anything.
    purpose: Option<leaving::Purpose>,
    /// The last tick the person was in the network's game.
    linked_tick: u32,
}

/// A storm, shared by the frame it drives (`crate::Options::storm`).
#[derive(Debug)]
pub struct Storm(RefCell<State>);

thread_local! {
    /// What the program would have started in a process of its own: a game from the menus, the
    /// menus after a game.
    static STARTED: RefCell<Vec<Vec<String>>> = const { RefCell::new(Vec::new()) };
}

/// Whether a storm takes `arguments`, which the program would start itself again with: always,
/// for a test starts no other program.
pub fn takes(arguments: &[std::ffi::OsString]) {
    let words = arguments.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    STARTED.with_borrow_mut(|started| started.push(words));
}

impl Storm {
    fn new(seed: u64, frames: u64, log: Option<&Path>, trace: Option<&Path>) -> Rc<Storm> {
        let log = log.map(|path| std::fs::File::create(path).expect("a trace to write"));
        let trace = trace.map(|path| {
            let text = std::fs::read_to_string(path).expect("a trace to play");
            text.lines().map(|line| step::parse(line).expect("a trace's line")).collect()
        });
        Rc::new(Storm(RefCell::new(State {
            random: Random::new(seed),
            waiting: VecDeque::new(),
            trace,
            log,
            left: frames,
            seen: Seen::default(),
            befalls: Vec::new(),
            tally: Tally::default(),
            linked: false,
            purpose: None,
            linked_tick: 0,
        })))
    }

    /// A storm of one of several people of a game in one process.
    fn linked(self: Rc<Storm>) -> Rc<Storm> {
        self.0.borrow_mut().linked = true;
        self
    }

    /// What the person does on purpose.
    fn means_to(&self, purpose: Option<leaving::Purpose>) {
        self.0.borrow_mut().purpose = purpose;
    }

    /// What is done to the world as the game starts.
    fn start_with(&self, step: Option<Step>) {
        self.0.borrow_mut().waiting.extend(step.map(|s| vec![s]));
    }

    /// The next frame's steps, or none when the storm is over.
    fn next(&self) -> Option<Vec<Step>> {
        let mut state = self.0.borrow_mut();
        let state = &mut *state;
        if state.left == 0 {
            return None;
        }
        state.left -= 1;
        let mut steps = if let Some(trace) = state.trace.as_mut() {
            trace.pop_front()?
        } else {
            if state.waiting.is_empty() {
                let frame = state.tally.frames;
                let next = state.purpose.as_mut().map_or(leaving::Next::Random, |purpose| {
                    purpose.next(frame, &mut state.random, &state.seen)
                });
                if matches!(next, leaving::Next::Over) {
                    state.left = 0;
                    return None;
                }
                let leaving = state.linked && state.left < 60 && state.random.chance(60);
                let (name, frames) = if let leaving::Next::Do(gesture) = next {
                    gesture
                } else if leaving {
                    gestures::leave(&mut state.random, &state.seen)
                } else {
                    gestures::next(&mut state.random, &state.seen, state.linked)
                };
                *state.tally.gestures.entry(name).or_default() += 1;
                state.waiting.extend(frames);
            }
            state.waiting.pop_front().unwrap_or_default()
        };
        // The people of a LAN game here share one process, and so one frame's size.
        steps.retain(|step| !state.linked || !matches!(step, Step::Size(..)));
        if let Some(log) = state.log.as_mut() {
            writeln!(log, "{}", step::line(&steps)).expect("the trace written");
        }
        state.tally.frames += 1;
        state.tally.events += steps.len() as u64;
        state.befalls = steps.iter().filter(|s| s.on_world()).copied().collect();
        Some(steps)
    }

    /// Plays the storm through `draw_frame` until it or the program ends, a frame at a time, as
    /// `crate::event_loop` plays a window's.
    pub fn run(&self, draw_frame: &mut crate::DrawFrame<'_>) -> Result<String, String> {
        let mut pixels = blank();
        let mut timings = crate::Timings::new(false);
        let (mut held, mut mouse) = (Vec::new(), (-1, -1));
        let (mut hand, mut edge) = (crate::hand::Hand::default(), Default::default());
        let mut repeat = crate::key_repeat::Repeat::default();
        let (mut frame, mut left_handed, mut saves) = (0u64, false, u64::MAX);
        while let Some(steps) = self.next() {
            for step in &steps {
                if let Step::Size(width, height) = *step {
                    crate::display::set_frame((width, height));
                    pixels = blank();
                }
            }
            let mut events: Vec<platform::Event> = steps.iter().filter_map(Step::event).collect();
            // As `crate::mouse_options::Mouse::frame`, which needs the window.
            if saves != crate::preferences::saves() {
                saves = crate::preferences::saves();
                left_handed =
                    !crate::preferences::Preferences::load(Path::new(".")).right_hand_mouse;
            }
            if left_handed {
                crate::mouse_options::swap(&mut events);
            }
            // The window closed: `crate::event_loop` returns, and `crate::play` drops the session.
            if !crate::take_input(&events, &mut held, &mut mouse) {
                return Ok("the window closed".to_owned());
            }
            let now = frame * 50;
            repeat.retime(&mut events, &held, now);
            let mut turns = hand.take_counted(&events, None);
            let now = u32::try_from(now).unwrap_or(u32::MAX);
            let on_edge = crate::hand::edge(&mut edge, mouse, crate::display::frame(), now);
            turns.edge = on_edge && !hand.grabbing();
            let input = crate::Input { held: &held, mouse, events: &events, turns };
            if draw_frame(input, frame, &mut pixels, &mut timings).is_none() {
                return Ok("the program ended".to_owned());
            }
            frame += 1;
        }
        Ok("the storm is over".to_owned())
    }

    /// What the frame does to the world itself, and where the camera goes, before its input.
    pub fn befall(
        &self,
        world: Option<&mut game::world::World<'_>>,
        camera: &mut view::scene::Camera,
    ) {
        let befalls = std::mem::take(&mut self.0.borrow_mut().befalls);
        let Some(world) = world else { return };
        for step in befalls {
            step.befall(world, camera);
        }
    }

    /// Looks at what a frame of a game showed.
    pub fn look(&self, shown: Shown<'_, '_>) {
        let mut state = self.0.borrow_mut();
        state.linked |= shown.session.network.is_some();
        state.seen = Seen::game(shown);
        if state.seen.linked {
            state.linked_tick = state.seen.tick;
        }
        let State { seen, tally, .. } = &mut *state;
        tally.classes.extend(seen.chosen.iter().copied());
        tally.forms.extend(seen.form);
    }

    /// Looks at what a frame of the menus showed; their LAN screen opens on ports of its own.
    pub fn look_at_menus(&self, menus: &mut crate::menus::Menus) {
        menus.lan_ports = lan::Ports::ANY;
        let mut state = self.0.borrow_mut();
        state.seen = Seen::menus(menus);
        let State { seen, tally, .. } = &mut *state;
        tally.forms.extend(seen.form);
    }

    fn over(&self) -> bool {
        let state = self.0.borrow();
        state.left == 0 || state.trace.as_ref().is_some_and(VecDeque::is_empty)
    }

    fn report(&self) -> String {
        let state = self.0.borrow();
        let tally = &state.tally;
        format!(
            "storm: {} events, linked until tick {}, {} frames, {} games, {} classes selected, \
             forms {:?}, {:?}",
            tally.events,
            state.linked_tick,
            tally.frames,
            tally.games,
            tally.classes.len(),
            tally.forms,
            tally.gestures
        )
    }
}

fn blank() -> Vec<u32> {
    vec![0u32; (crate::display::frame().0 * crate::display::frame().1) as usize]
}

/// The program's options for `arguments`, driven by `storm`.
fn options(arguments: &[String], storm: &Rc<Storm>) -> Result<crate::Options, String> {
    let mut options = crate::parse(arguments)?;
    let picture = std::env::temp_dir().join(format!("ee-storm-{}.bmp", std::process::id()));
    options.capture = Some(picture.to_string_lossy().into_owned());
    options.renderer = Some(crate::preferences::Renderer::Software);
    options.storm = Some(Rc::clone(storm));
    Ok(options)
}

/// Plays `arguments`, then whatever the program would have started after them, until the
/// storm is over.
fn play_on(first: Vec<String>, storm: &Rc<Storm>) {
    let mut next = first;
    while !storm.over() {
        let options = options(&next, storm).unwrap_or_else(|e| panic!("{next:?}: {e}"));
        println!("storm: playing {next:?}");
        let _ = STARTED.take();
        storm.0.borrow_mut().waiting.clear();
        storm.0.borrow_mut().tally.games += 1;
        match crate::play(&options, None) {
            Ok(crate::Played::Lan(started)) => {
                storm.0.borrow_mut().tally.games += 1;
                lan_storm::play_started(*started, storm, None);
            }
            Ok(crate::Played::Report(_)) => {}
            // Told to the person and no crash: a map that does not fit, a file that does not read.
            Err(error) => println!("storm: {error}"),
        }
        let menus = vec!["--menus".to_owned(), "main".to_owned(), "--no-intro".to_owned()];
        let asked = STARTED.take().pop();
        // The editor is a program of its own, which the storm leaves alone.
        next = asked.filter(|words| !words.iter().any(|w| w == "--edit")).unwrap_or(menus);
    }
}

/// The settings of the random map of `random`'s storm.
fn random_map(random: &mut Random) -> Vec<String> {
    let here = Path::new(".");
    let choices = crate::skirmish::choices(here).expect("the user's databases");
    let seed = random.below(1 << 30);
    let mut made = crate::setup::Setup::new(choices, seed);
    let types = crate::skirmish::map_types(here).len();
    let settings = &mut made.settings;
    settings.map_type = u16::try_from(random.below(u32::try_from(types).unwrap())).unwrap();
    settings.map_size = u8::try_from(random.below(2)).unwrap();
    settings.epoch_end = crate::setup::EPOCHS - 1;
    settings.epoch_start = u8::try_from(random.below(u32::from(crate::setup::EPOCHS))).unwrap();
    settings.resources = u8::try_from(random.below(6)).unwrap();
    settings.wonders = u8::try_from(random.below(3)).unwrap();
    settings.victory = random.chance(50);
    settings.extras.checks = core::array::from_fn(|_| random.chance(50));
    let encoded = settings.encode();
    vec!["--random-map".to_owned(), encoded]
}

/// Every scenario under the campaigns, in order.
fn scenarios(folder: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            scenarios(&path, found);
        } else if path.extension().is_some_and(|e| e == "scn") {
            found.push(path);
        }
    }
}

/// The value of an environment variable of the storm's, if it is set.
fn asked(name: &str) -> Option<String> {
    std::env::var(format!("EE_STORM_{name}")).ok()
}

/// One storm, in the process and folder [`Run`] made for it.
#[test]
#[ignore = "a storm's own process, which the others start"]
fn child() {
    let Some(seed) = asked("SEED").and_then(|s| s.parse::<u64>().ok()) else { return };
    std::env::set_current_dir(asked("FOLDER").expect("a folder of its own")).unwrap();
    let kind = asked("KIND").and_then(|k| Kind::named(&k)).expect("a kind");
    let frames = asked("FRAMES").and_then(|f| f.parse().ok()).expect("a length");
    let (log, trace) = (asked("LOG").map(PathBuf::from), asked("TRACE").map(PathBuf::from));
    // The game's settings are drawn apart from the events, so that a trace keeps its game.
    let mut random = Random::new(seed ^ 0x5e77_1e55);
    const SIZES: [(u32, u32); 6] =
        [(640, 480), (800, 600), (320, 240), (1024, 768), (900, 420), (500, 700)];
    crate::display::set_frame(*random.pick(&SIZES));
    let storm = Storm::new(seed, frames, log.as_deref(), trace.as_deref());
    match kind {
        Kind::Game => play_on(random_map(&mut random), &storm),
        Kind::Scenario => {
            let mut found = Vec::new();
            scenarios(Path::new("game/campaigns"), &mut found);
            let path = random.pick(&found).to_string_lossy().into_owned();
            play_on(vec!["--scenario".to_owned(), path, "--briefing".to_owned()], &storm);
        }
        Kind::Menus => play_on(vec!["--no-intro".to_owned()], &storm),
        Kind::Room => lan_storm::rooms((seed, frames), &mut random, log.as_deref()),
        Kind::Lan => lan_storm::run((seed, frames), &mut random, log.as_deref()),
    }
    crate::save_writer::finish();
    // The people of a LAN game told their own.
    if ![Kind::Lan, Kind::Room].contains(&kind) {
        println!("{}", storm.report());
    }
}

/// A storm to run in a process of its own.
struct Run<'a> {
    kind: Kind,
    seed: u64,
    frames: u64,
    log: Option<&'a Path>,
    trace: Option<&'a Path>,
}

impl Run<'_> {
    /// Runs it, and gives its report, or all it printed when it crashed.
    fn go(&self) -> Result<String, String> {
        let folder = folder::Folder::new(&folder::root()).expect("a folder of its own");
        let program = std::env::current_exe().expect("this program");
        let mut command = std::process::Command::new(program);
        command
            .args(["storm::child", "--exact", "--ignored", "--nocapture", "--test-threads=1"])
            .env("EE_STORM_SEED", self.seed.to_string())
            .env("EE_STORM_FRAMES", self.frames.to_string())
            .env("EE_STORM_KIND", self.kind.name())
            .env("EE_STORM_FOLDER", folder.path())
            .env("RUST_MIN_STACK", (64u32 << 20).to_string())
            .env("RUST_BACKTRACE", "1")
            .env_remove("EE_STORM_TRACE")
            .env_remove("EE_STORM_LOG");
        self.log.iter().for_each(|path| {
            command.env("EE_STORM_LOG", path);
        });
        self.trace.iter().for_each(|path| {
            command.env("EE_STORM_TRACE", path);
        });
        let output = command.output().expect("this program runs");
        let said = String::from_utf8_lossy(&output.stdout).into_owned()
            + &String::from_utf8_lossy(&output.stderr);
        // The people of a LAN game told one each.
        let told = said.lines().filter(|l| {
            l.contains("storm leaving: ") || l.contains("storm: ") && l.contains(" events")
        });
        let report = told.collect::<Vec<_>>().join(" | ");
        // The people of a LAN game must also compute one world.
        let fine = output.status.success() && !said.contains(OUT_OF_SYNC);
        if fine && !report.is_empty() { Ok(report) } else { Err(said) }
    }
}

/// What `crate::won::playing` says of a checksum that differs.
const OUT_OF_SYNC: &str = ": out of sync, slots";

/// The panic in what a storm printed: its place, and its words.
fn panic_in(said: &str) -> String {
    if !said.contains("panicked at") && said.contains(OUT_OF_SYNC) {
        return "out of sync".to_owned();
    }
    let mut lines = said.lines().skip_while(|l| !l.contains("panicked at"));
    let place = lines.next().unwrap_or("no panic").trim();
    let place = place.split("panicked at ").last().unwrap_or(place);
    format!("{place} {}", lines.next().unwrap_or(""))
}

/// Storms short enough for every run of the suite.
fn short(kind: Kind, seed: u64, frames: u64) {
    if !folder::has_game() {
        eprintln!("no game data; skipping");
        return;
    }
    let run = Run { kind, seed, frames, log: None, trace: None };
    match run.go() {
        Ok(report) => println!("{report}"),
        Err(said) => panic!("seed {seed} of {}: {}\n{said}", kind.name(), panic_in(&said)),
    }
}

/// A random map game takes a storm.
#[test]
fn a_game_takes_a_storm() {
    short(Kind::Game, 1, 200);
}

/// The menus take a storm.
#[test]
fn the_menus_take_a_storm() {
    short(Kind::Menus, 1, 400);
}

/// Many storms, as the environment asks (the module's words); fails when any crashed, each
/// crash told by its place with the seeds that met it.
#[test]
#[ignore = "runs for as long as it is asked to"]
fn long() {
    let seeds = asked("SEEDS").unwrap_or_else(|| "1-20".to_owned());
    let (first, last) = seeds.split_once('-').expect("FIRST-LAST");
    let (first, last): (u64, u64) = (first.parse().unwrap(), last.parse().unwrap());
    let frames = asked("FRAMES").map_or(6000, |f| f.parse().unwrap());
    let jobs: usize = asked("JOBS").map_or(3, |j| j.parse().unwrap());
    let kinds: Vec<Kind> = match asked("KIND") {
        Some(kind) => vec![Kind::named(&kind).expect("a kind")],
        None => Kind::ALL.iter().map(|(_, kind)| *kind).collect(),
    };
    let keep = asked("KEEP").map_or_else(std::env::temp_dir, PathBuf::from);
    std::fs::create_dir_all(&keep).unwrap();
    let next = std::sync::atomic::AtomicU64::new(first);
    let crashes = std::sync::Mutex::new(BTreeMap::<String, Vec<String>>::new());
    std::thread::scope(|scope| {
        for _ in 0..jobs {
            scope.spawn(|| {
                loop {
                    let seed = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if seed > last {
                        return;
                    }
                    let kind = kinds[usize::try_from(seed).unwrap() % kinds.len()];
                    let name = format!("{}-{seed}", kind.name());
                    let log = keep.join(format!("{name}.trace"));
                    let run = Run { kind, seed, frames, log: Some(&log), trace: None };
                    match run.go() {
                        Ok(report) => {
                            println!("{name}: {report}");
                            let _ = std::fs::remove_file(&log);
                        }
                        Err(said) => {
                            let place = panic_in(&said);
                            println!("{name}: CRASH {place}");
                            std::fs::write(keep.join(format!("{name}.txt")), &said).unwrap();
                            crashes.lock().unwrap().entry(place).or_default().push(name);
                        }
                    }
                }
            });
        }
    });
    let crashes = crashes.into_inner().unwrap();
    for (place, names) in &crashes {
        println!("{} of {place}: {names:?}", names.len());
    }
    assert!(crashes.is_empty(), "{} crashes", crashes.len());
}

/// Cuts the trace in `EE_STORM_TRACE` to the fewest frames that still end in its panic, and
/// writes it beside it with `.short`: halves of it left out, then quarters, and so on, then
/// each frame's steps.
#[test]
#[ignore = "takes a trace"]
fn shrink() {
    let Some(path) = asked("TRACE").map(PathBuf::from) else { return };
    let kind = asked("KIND").and_then(|k| Kind::named(&k)).expect("a kind");
    let seed = asked("SEEDS").and_then(|s| s.parse().ok()).expect("its seed");
    let jobs: usize = asked("JOBS").map_or(4, |j| j.parse().unwrap());
    let short = path.with_extension("short");
    let crash = |lines: &[String], name: &str| {
        let trace = std::env::temp_dir().join(format!("ee-shrink-{}-{name}", std::process::id()));
        std::fs::write(&trace, lines.join("\n") + "\n").unwrap();
        let run = Run { kind, seed, frames: u64::MAX, log: None, trace: Some(&trace) };
        let place = run.go().err().map(|said| panic_in(&said));
        let _ = std::fs::remove_file(&trace);
        place
    };
    let text = std::fs::read_to_string(&path).unwrap();
    let mut kept: Vec<String> = text.lines().map(str::to_owned).collect();
    let wanted = crash(&kept, "whole").expect("the trace crashes when played back");
    println!("{} frames: {wanted}", kept.len());
    let mut part = kept.len().div_ceil(2);
    while part > 0 {
        let mut at = 0;
        while at < kept.len() {
            // Several cuts at once, the first that still crashes taken.
            let cuts: Vec<Vec<String>> = (0..jobs)
                .map(|job| at + job * part)
                .take_while(|from| *from < kept.len())
                .map(|from| {
                    let to = (from + part).min(kept.len());
                    kept[..from].iter().chain(&kept[to..]).cloned().collect()
                })
                .collect();
            let tried = cuts.len();
            let found = std::thread::scope(|scope| {
                let runs: Vec<_> = cuts
                    .iter()
                    .enumerate()
                    .map(|(job, cut)| {
                        let (crash, wanted) = (&crash, &wanted);
                        scope.spawn(move || crash(cut, &job.to_string()).as_ref() == Some(wanted))
                    })
                    .collect();
                runs.into_iter().map(|run| run.join().unwrap()).collect::<Vec<bool>>()
            });
            match found.iter().position(|crashed| *crashed) {
                Some(job) => {
                    kept = cuts[job].clone();
                    at += job * part;
                    std::fs::write(&short, kept.join("\n") + "\n").unwrap();
                    println!("{} frames", kept.len());
                }
                None => at += tried * part,
            }
        }
        part /= 2;
    }
    println!("{}", kept.join("\n"));
    println!("{wanted}");
}
