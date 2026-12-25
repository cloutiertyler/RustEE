//! Recordings made and watched as the program does it, through a whole game's frames
//! (`crate::step_game`) with no window: the kinds of game a recording covers, and every control
//! a watcher has. Whatever the watcher does, the recording must end on the checksum it ends on
//! when nobody touches anything. All of it needs the user's game files and skips without them.

use crate::session::Session;
use crate::{message_box, parse, select, sim, tape};
use game::command::Action;
use game::world::World;
use platform::{Button, Event, KEY_ESCAPE, Key};
use std::path::{Path, PathBuf};

/// The whole repository, whose `game/` holds the user's files.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Whether the user's files are there.
fn has_game() -> bool {
    let here = root();
    let there = here.join("game/data/db").exists()
        && here.join("game/data/textures").exists()
        && here.join(crate::skirmish::SCRIPTS).exists()
        && here.join(crate::triggers::WATERLOO).exists();
    if !there {
        eprintln!("no game data; skipping");
    }
    there
}

/// A file for a test's recording, unique to the process and the test, removed at its end.
pub struct File(pub String);

impl File {
    pub fn new(name: &str) -> File {
        let file = format!("ee-replay-{}-{name}.eerp", std::process::id());
        File(std::env::temp_dir().join(file).to_str().unwrap().to_owned())
    }
}

impl Drop for File {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// What a test sees and touches before each frame.
pub struct Now<'a, 'w, 't> {
    pub frame: u32,
    world: &'a mut World<'w>,
    triggers: Option<&'a mut game::triggers::Triggers<'t>>,
    pub session: &'a mut Session,
    selection: &'a mut select::Selection,
}

impl Now<'_, '_, '_> {
    /// How far the replay watched has got, and how long it is.
    fn progress(&self) -> (usize, usize) {
        let tape::Tape::Play(playback) = &self.session.tape else { return (0, 0) };
        playback.progress()
    }

    /// The options form's Restart Game, its question answered.
    fn restart(&mut self) {
        let game = (&mut *self.world, self.triggers.as_deref_mut());
        let person = (&mut *self.selection, &mut *self.session);
        crate::options_action((crate::hud::RESTART_GAME, None), game, person);
    }

    /// Whether the replay watched has ended.
    pub fn over(&self) -> bool {
        let begun = self.frame > 0;
        let told = self.session.message.as_ref().map(|m| &m.text);
        assert!(!begun || self.session.tape.plays(), "it does not play: {told:?}");
        begun && !self.session.tape.plays_on()
    }
}

/// How a game ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    pub tick: u32,
    /// The world's, the triggers' and the computer players' checksum.
    pub checksum: u64,
    /// Why the playback stopped, when one did.
    pub failed: Option<String>,
    /// Turns played and recorded, of a playback.
    pub progress: (usize, usize),
    quit: bool,
}

/// Plays the game of `arguments` (with `--record FILE` or `--replay FILE` among them) frame by
/// frame, each `milliseconds` of real time, through the program's own frame. `each` gives the
/// frame's input, or ends the game with none.
pub fn play(
    arguments: &[String],
    milliseconds: u64,
    each: &mut dyn FnMut(Now<'_, '_, '_>) -> Option<Vec<Event>>,
) -> Result<Ended, String> {
    let here = root();
    let mut options = parse(&tape::arguments_with_start(arguments)?)?;
    options.mute = true;
    let (world_seen, units, (simulation, data, labels)) = crate::load_sources(&here, &options)?;
    let mut simulation = simulation.ok_or("no game")?;
    let units = units.ok_or("no units")?;
    let (mut script, _) = crate::scenario_script(&here, &options, true)?;
    let setup = crate::computer_setup(&simulation);
    let mut world = simulation.world()?;
    let resumed = crate::resume_table(&options, Some(&mut world))?;
    let made = (Some(&mut *world), data.as_ref(), Some(setup));
    let (mut computers, mut scripted) = crate::scenario_players(made, script.as_mut(), &options)?;
    let models = crate::scene::models_of(&units);
    let colours = crate::world_colours(world_seen.as_ref());
    let dressing = crate::game_dressing(&here, (Some(&world), Some(&units)), &colours, &[])?;
    let mut selection = crate::new_selection(options.player, Some(&units), &models);
    let (mut session, mut speaker) =
        crate::begin(&here, (labels, None), (&options, None), &dressing);
    session.start_at(&world);
    resumed.into_iter().for_each(|r| r.take_up(&mut session));
    session.fixed_frame = Some(milliseconds * 1_000_000);
    let side = world.map().side() as f32;
    let mut camera = sim::camera_over(Some(&world), options.player, side);
    let (mut live, mut timings) = (Vec::new(), crate::Timings::new(false));
    for frame in 0..200_000 {
        let now = Now {
            frame,
            world: &mut world,
            triggers: scripted.as_mut().map(|r| &mut r.triggers),
            session: &mut session,
            selection: &mut selection,
        };
        let Some(events) = each(now) else { break };
        let step = (&mut *world, (computers.as_mut(), scripted.as_mut()), &units, &mut live);
        let mut playing =
            crate::Playing::of(&mut camera, &mut selection, &mut session, &mut speaker);
        crate::step_game(&events, &dressing, step, (&mut playing, &mut timings));
        if session.quit {
            break;
        }
    }
    let all = lockstep::Scenario {
        computers: computers.as_mut(),
        triggers: scripted.as_mut().map(|r| &mut r.triggers),
        events: None,
    };
    let checksum = lockstep::Players::checksum(&all, &world);
    let (failed, progress) = match &session.tape {
        tape::Tape::Play(playback) => (playback.failed.clone(), playback.progress()),
        _ => (None, (0, 0)),
    };
    Ok(Ended { tick: world.tick(), checksum, failed, progress, quit: session.quit })
}

/// Words of a command line.
fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

/// `arguments` recorded into `file`.
fn recording(arguments: &[String], file: &File) -> Vec<String> {
    [arguments, &words(&["--record", &file.0])].concat()
}

/// The replay in `file` alone: it says what game it is of.
pub fn replaying(file: &File) -> Vec<String> {
    words(&["--replay", &file.0])
}

/// Records `ticks` of the game of `arguments`, a tick a frame, its person ordering something
/// now and then.
fn record(arguments: &[String], file: &File, ticks: u32) -> Ended {
    let mut first = None;
    let mut state = 5;
    play(&recording(arguments, file), 50, &mut |now| {
        let first = *first.get_or_insert(now.world.tick());
        let over = now.session.presentation.over.is_some();
        if over || now.world.tick() >= first + ticks {
            return None;
        }
        if now.frame % 7 == 3 {
            order(&now, &mut state).into_iter().for_each(|action| {
                now.selection.command(now.world, action);
            });
        }
        Some(Vec::new())
    })
    .unwrap()
}

/// An order for a unit of the person's: the LAN party's.
fn order(now: &Now<'_, '_, '_>, state: &mut u64) -> Option<Action> {
    crate::won::lan::party_order(now.world, now.selection.player, state)
}

/// Watches `file` at a tick a frame, untouched, and expects the end `recorded`.
fn watch_plainly(file: &File, recorded: &Ended, ticks: usize) {
    let watched = play(&replaying(file), 50, &mut |now| (!now.over()).then(Vec::new)).unwrap();
    assert_eq!(watched.failed, None, "every checksum agreed");
    assert_eq!(watched.progress, (ticks, ticks), "the whole recording");
    assert_eq!((watched.tick, watched.checksum), (recorded.tick, recorded.checksum), "its end");
}

/// A key pressed and let go within a frame.
fn key(key: Key) -> Vec<Event> {
    vec![Event::KeyDown(key), Event::KeyUp(key)]
}

/// The key of scan code `code`.
fn scanned(code: u8) -> Key {
    (0..=Key::MAX).find(|key| platform::scan_code(*key) == Some(code)).expect("a key of the code")
}

const KEYPAD_PLUS: u8 = 0x4e;
const KEYPAD_MINUS: u8 = 0x4a;
const F3: u8 = 0x3d;

/// The scenario of most tests: Waterloo, whose first minute is a cinematic with computer
/// players and triggers behind it.
fn waterloo() -> Vec<String> {
    words(&["--scenario", root().join(crate::triggers::WATERLOO).to_str().unwrap()])
}

/// A skirmish of `computers` computer players and the person on a map of the setup's size
/// `map_size` of type `name`.
fn skirmish(name: &str, map_size: u8, computers: usize) -> Vec<String> {
    let here = root();
    let choices = crate::skirmish::choices(&here).unwrap();
    let mut built = crate::setup::Setup::new(choices, 11);
    built.settings.map_size = map_size;
    built.set_epoch_start(0);
    let types = crate::skirmish::map_types(&here);
    let at = types.iter().position(|t| t == name).unwrap();
    built.settings.map_type = u16::try_from(at).unwrap();
    for (at, slot) in built.settings.slots.iter_mut().enumerate().skip(1) {
        let taken = at <= computers;
        slot.kind = if taken { crate::setup::Kind::Computer } else { crate::setup::Kind::Closed };
    }
    words(&["--random-map", &built.settings.encode()])
}

/// Every control a watcher has, on a campaign's mission with its cinematic, triggers and computer
/// players: watched untouched, at every pace, paused and let go again (also with the pace
/// changed while paused and in the same frame), with orders clicked and every hot key pressed,
/// and started again in the middle. Each ends on the checksum the recorded game ended on, having
/// played every tick; a pause plays none, and a pace plays its own number of them.
#[test]
fn a_watcher_changes_nothing() {
    if !has_game() {
        return;
    }
    let file = File::new("controls");
    let ticks = 400;
    let recorded = record(&waterloo(), &file, ticks);
    watch_plainly(&file, &recorded, 400);
    let same = |name: &str, each: &mut dyn FnMut(Now<'_, '_, '_>) -> Option<Vec<Event>>| {
        let watched = play(&replaying(&file), 50, each).unwrap();
        assert_eq!(watched.failed, None, "{name}: every checksum agreed");
        assert_eq!(watched.progress, (400, 400), "{name}: the whole recording");
        let (watched, end) = ((watched.tick, watched.checksum), (recorded.tick, recorded.checksum));
        assert_eq!(watched, end, "{name}: the recorded game's end");
    };
    paces(&same);
    pauses(&same);
    same("orders clicked and keys pressed", &mut meddle());
    let mut restarted = false;
    same("started again", &mut |mut now| {
        if now.progress().0 == 150 && !restarted {
            restarted = true;
            now.restart();
        }
        (!now.over()).then(Vec::new)
    });
    assert!(restarted, "in the middle");
}

type Same<'a> = dyn Fn(&str, &mut dyn FnMut(Now<'_, '_, '_>) -> Option<Vec<Event>>) + 'a;

/// The keypad's speed keys, every pace up and down: each shows its own number of ticks in a
/// second of frames, the world's own speed staying the recorded game's.
fn paces(same: &Same<'_>) {
    let keys = [KEYPAD_PLUS, KEYPAD_PLUS, KEYPAD_PLUS, KEYPAD_MINUS, KEYPAD_MINUS, KEYPAD_MINUS];
    let keys = [&keys[..], &[KEYPAD_MINUS, KEYPAD_MINUS, KEYPAD_PLUS, KEYPAD_PLUS]].concat();
    // What twenty frames of 50 ms show after each key: double at each step, 400% the most and
    // 25% the least.
    let shown = [40, 80, 80, 40, 20, 10, 5, 5, 10, 20];
    assert_eq!(keys.len(), shown.len(), "a figure a key");
    let (mut at, mut since) = (0, 0);
    same("every pace", &mut |now| {
        let played = now.progress().0;
        if now.frame % 21 != 1 || at > keys.len() {
            return (!now.over()).then(Vec::new);
        }
        if at > 0 {
            // The key's own frame and twenty after it, less what was owed a tick's fraction.
            let due = shown[at - 1] * 21 / 20;
            let ran = played - since;
            assert!(ran.abs_diff(due) <= 1, "key {at}: {ran} ticks for {due}");
        }
        since = played;
        at += 1;
        Some(keys.get(at - 1).map_or_else(Vec::new, |code| key(scanned(*code))))
    });
    assert!(at > keys.len(), "every key pressed");
}

/// The person's pause and an open form's: nothing plays, also while the pace changes, and the
/// replay goes on from where it stood.
fn pauses(same: &Same<'_>) {
    let mut held = 0;
    same("paused and let go", &mut |now| {
        let played = now.progress().0;
        let events = match now.frame {
            20 | 60 | 100 | 140 => key(scanned(F3)),
            // A pace asked for while the replay stands, and one with the pause in one frame.
            30 | 160 => key(scanned(KEYPAD_PLUS)),
            105 => key(scanned(KEYPAD_MINUS)),
            180 => [key(scanned(KEYPAD_PLUS)), key(scanned(F3))].concat(),
            200 => [key(scanned(F3)), key(scanned(KEYPAD_MINUS))].concat(),
            _ => Vec::new(),
        };
        if now.frame == 21 {
            held = played;
        }
        if (21..60).contains(&now.frame) || now.frame == 60 {
            assert_eq!(played, held, "paused at frame {}", now.frame);
        }
        if now.frame == 62 {
            assert!(played > held, "going on");
        }
        (!now.over()).then_some(events)
    });
    assert!(held > 0, "paused in the middle");
}

/// A watcher who touches everything: clicks and drags anywhere, right clicks on the map and the
/// minimap, orders given to the recorded person's own units, every key there is with Shift,
/// Control and Alt, Escape in the cinematic and at the messages.
fn meddle() -> impl FnMut(Now<'_, '_, '_>) -> Option<Vec<Event>> {
    let mut state = 99u64;
    move |now| {
        if now.over() {
            return None;
        }
        let size = crate::display::frame();
        let mut below = |bound: u32| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            u32::try_from(state >> 33).unwrap() % bound
        };
        let at = (below(size.0).cast_signed(), below(size.1).cast_signed());
        let button = [Button::Left, Button::Right][below(2) as usize];
        // A form opened by some key closes again, so the rest reaches the game.
        if now.frame % 9 == 0 {
            now.session.open = None;
            now.session.message = None;
            now.session.summary = None;
            now.session.paused = false;
            (now.session.quit, now.session.aim) = (false, None);
        }
        if now.frame % 5 == 0 {
            let own = now.world.units().iter().filter(|u| u.alive && u.owner == 1);
            now.selection.selected = own.take(4).map(|u| u.id).collect();
        }
        let first = Event::MouseDown { button, x: at.0, y: at.1 };
        let last = Event::MouseUp { button, x: at.0 + 1, y: at.1 };
        Some(match now.frame % 4 {
            0 => vec![first, last],
            1 => {
                let held = [platform::KEY_SHIFT, platform::KEY_CONTROL, platform::KEY_ALT];
                let held = held[below(3) as usize];
                let pressed = Key::try_from(below(128)).unwrap();
                let pressed = [Event::KeyDown(pressed), Event::KeyUp(pressed)];
                [&[Event::KeyDown(held)][..], &pressed, &[Event::KeyUp(held)]].concat()
            }
            2 => key(Key::try_from(below(128)).unwrap()),
            _ if below(3) == 0 => key(KEY_ESCAPE),
            _ => vec![first, last],
        })
    }
}

/// A recording with one checksum changed stops at that tick, says so once on the screen and in
/// a message box, and the game stands there whatever is pressed. Started again it stops there
/// again.
#[test]
fn a_difference_stops_the_replay_and_says_where() {
    if !has_game() {
        return;
    }
    let file = File::new("differs");
    record(&waterloo(), &file, 120);
    let mut bytes = std::fs::read(&file.0).unwrap();
    let records: Vec<usize> = checksums(&bytes);
    assert_eq!(records.len(), 120, "a checksum a tick");
    bytes[records[79] + 5] ^= 1;
    std::fs::write(&file.0, &bytes).unwrap();
    let (mut told, mut again) = (String::new(), false);
    let watched = play(&replaying(&file), 50, &mut |mut now| {
        if now.over() && told.is_empty() {
            let shown = now.session.message.take().expect("a message box");
            told = shown.text;
        }
        if now.frame == 200 {
            assert_eq!(now.progress(), (80, 120), "stands where it differed");
            again = true;
            now.restart();
        }
        (now.frame < 400).then(|| key(scanned(KEYPAD_PLUS)))
    })
    .unwrap();
    assert!(told.contains("tick 80") && told.contains("checksum differs"), "{told}");
    assert!(again, "started again");
    assert_eq!((watched.tick, watched.progress), (80, (80, 120)), "and stopped there again");
}

/// Where each checksum record of a recording begins.
fn checksums(bytes: &[u8]) -> Vec<usize> {
    let mut at = lockstep::replay::HEADER_BYTES as usize;
    let mut found = Vec::new();
    while at < bytes.len() {
        at += match bytes[at] {
            2 => {
                found.push(at);
                13
            }
            4 => 2,
            _ => 5 + u32::from_le_bytes(bytes[at + 1..at + 5].try_into().unwrap()) as usize,
        };
    }
    assert_eq!(at, bytes.len(), "whole records");
    found
}

/// The person's Escape in the recorded game, which ends a cinematic and a message, is recorded:
/// Waterloo's opening skipped plays back to the same end, and is not the game it is unskipped.
#[test]
fn a_skipped_cinematic_plays_back() {
    if !has_game() {
        return;
    }
    let (file, plain) = (File::new("skipped"), File::new("unskipped"));
    let game = |file: &File, skips: bool| {
        play(&recording(&waterloo(), file), 50, &mut |now| {
            let escape = skips && [60, 200, 260, 320].contains(&now.frame);
            assert!(now.frame != 60 || now.session.presentation.cinematic(), "in the opening");
            (now.frame < 500).then(|| if escape { key(KEY_ESCAPE) } else { Vec::new() })
        })
        .unwrap()
    };
    let (skipped, whole) = (game(&file, true), game(&plain, false));
    assert_eq!(skipped.tick, whole.tick, "as many ticks");
    assert_ne!(skipped.checksum, whole.checksum, "another game");
    watch_plainly(&file, &skipped, 500);
    watch_plainly(&plain, &whole, 500);
}

/// Restart Game while recording starts the recording over: what is in the file is the game
/// started again, which plays back.
#[test]
fn a_recording_starts_over_with_its_game() {
    if !has_game() {
        return;
    }
    let file = File::new("restarted");
    let mut state = 3;
    let recorded = play(&recording(&waterloo(), &file), 50, &mut |mut now| {
        if now.frame == 90 {
            now.restart();
            assert_eq!(now.world.tick(), 0, "back at the start");
        }
        if now.frame % 5 == 2 {
            let action = order(&now, &mut state);
            action.into_iter().for_each(|a| now.selection.command(now.world, a));
        }
        (now.frame < 240).then(Vec::new)
    })
    .unwrap();
    assert_eq!(recorded.tick, 150, "ninety ticks given up");
    let file_ticks = checksums(&std::fs::read(&file.0).unwrap()).len();
    assert_eq!(file_ticks, 150, "only the game started again");
    watch_plainly(&file, &recorded, 150);
}

/// A campaign's game started over after thirty ticks holds what it held just started, field by
/// field, after each of the first ticks, so that a field a save leaves out is named here, and not
/// only felt in a checksum later. Before the first tick a game just started has not yet divided
/// its map into sub-sectors, which a load does at once.
#[test]
fn a_restart_holds_what_a_start_holds() {
    let mut apart = std::collections::BTreeSet::new();
    let path = root().join(crate::triggers::WATERLOO);
    if has_game() && path.exists() {
        restarted_apart(path.to_str().unwrap(), &mut apart);
    }
    let told: Vec<&String> = apart.iter().take(40).collect();
    assert!(apart.is_empty(), "{} fields differ: {told:#?}", apart.len());
}

/// Puts into `apart` each field that differs after the first ticks between the scenario at
/// `path` started and started over.
fn restarted_apart(path: &str, apart: &mut std::collections::BTreeSet<String>) {
    let game = words(&["--scenario", path]);
    play(&game, 50, &mut |fresh| {
        let tick = fresh.world.tick();
        let mut restarted = false;
        play(&game, 50, &mut |mut now| {
            if now.world.tick() >= 30 && !restarted {
                now.restart();
                restarted = true;
            }
            if !restarted || now.world.tick() < tick {
                return Some(Vec::new());
            }
            assert_eq!(now.world.tick(), tick, "a tick a frame");
            if tick > 0 {
                game::save::compare::differences(fresh.world, now.world, &mut |name, slot| {
                    apart.insert(format!("tick {tick}: {name} {slot}"));
                });
            }
            None
        })
        .unwrap();
        (tick < 3).then(Vec::new)
    })
    .unwrap();
}

/// An eight-seat random map with seven computer players, its person giving orders.
#[test]
fn an_eight_seat_random_map_plays_back() {
    if !has_game() {
        return;
    }
    let file = File::new("eight");
    let recorded = record(&skirmish("Continental", 2, 7), &file, 1200);
    watch_plainly(&file, &recorded, 1200);
}

/// A campaign's mission for two minutes: its opening cinematic, its triggers and its computer
/// players, with the person's orders.
#[test]
fn a_campaign_mission_plays_back() {
    if !has_game() {
        return;
    }
    let file = File::new("mission");
    let recorded = record(&waterloo(), &file, 2400);
    watch_plainly(&file, &recorded, 2400);
}

/// A recording damaged anywhere, cut anywhere, or of an old or unknown version is refused, or
/// stops somewhere: none panics, and none is said to have played whole on another end.
#[test]
fn damaged_recordings_never_panic() {
    if !has_game() {
        return;
    }
    let file = File::new("damaged");
    let recorded = record(&waterloo(), &file, 40);
    let bytes = std::fs::read(&file.0).unwrap();
    let mut state = 17u64;
    let mut below = |bound: usize| {
        state =
            state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(state >> 33).unwrap() % bound
    };
    let (mut refused, mut stopped, mut played) = (0, 0, 0);
    for round in 0..24 {
        let mut bad = bytes.clone();
        match round % 4 {
            0 => bad.truncate(below(bytes.len())),
            1 => bad[4..8].copy_from_slice(&[[0, 2, 8, 255][round / 4 % 4], 0, 0, 0]),
            2 => {
                let at = below(bytes.len());
                bad[at] ^= 1 << below(8);
            }
            _ => {
                let at = 21 + below(bytes.len() - 21);
                bad.drain(at..(at + 1 + below(8)).min(bytes.len()));
            }
        }
        std::fs::write(&file.0, &bad).unwrap();
        // The game is named, so a damaged start still builds one to play it on.
        let arguments = [waterloo(), replaying(&file)].concat();
        let watched = play(&arguments, 200, &mut |now| {
            (now.session.tape_asked.is_some() || now.session.tape.plays_on() || now.frame == 0)
                .then(Vec::new)
        });
        let watched = watched.unwrap();
        match (watched.progress, &watched.failed) {
            ((0, 0), _) => refused += 1,
            (_, Some(_)) => stopped += 1,
            ((ran, all), None) => {
                assert_eq!(ran, all, "round {round}: to its end");
                assert!(ran < 40 || watched.checksum == recorded.checksum, "round {round}");
                played += 1;
            }
        }
        // Without a game named, a damaged file is an error or the game it says.
        let _ = tape::arguments_with_start(&replaying(&file));
    }
    assert!(refused > 6, "{refused} refused, {stopped} stopped, {played} played");
}

/// A saved game opened as the program opens one (`--saved-game`) and recorded from its own tick
/// on: Waterloo ninety seconds in, with its triggers and computer players.
#[test]
fn a_resumed_saved_game_plays_back() {
    if !has_game() {
        return;
    }
    let file = std::fs::read(root().join(crate::triggers::WATERLOO)).unwrap();
    let parsed = scenario::Scenario::parse(&file).unwrap();
    let kind = scenario::ChunkKind::Other(8);
    let chunk = parsed.chunks().flatten().find(|c| c.kind == kind).unwrap();
    let mut physics = vec![0u8; chunk.unpacked_bytes() as usize];
    chunk.read_into(&mut physics).unwrap();
    let version = (chunk.major, chunk.minor);
    scenario::physics::set_game_milliseconds(&mut physics, version, 90_000.0).unwrap();
    let mut saved = vec![0u8; file.len() + physics.len()];
    let length = scenario::replace_chunks(&file, &[(kind, &physics[..])], &mut saved).unwrap();
    let (save, tape) = (File::new("resumed-save"), File::new("resumed"));
    std::fs::write(&save.0, &saved[..length as usize]).unwrap();
    let recorded = record(&words(&["--saved-game", &save.0]), &tape, 300);
    assert_eq!(recorded.tick, 1500, "from tick 1200 on");
    watch_plainly(&tape, &recorded, 300);
}

/// Leaving in the middle: Exit and its question's Yes show the summary, and the recording shows no
/// more behind it; the session ends there, as the summary's Exit ends it. A game played afterwards is the one it would have been with nothing watched
/// before it, and the recording left plays whole when it is watched again.
#[test]
fn a_watcher_leaves_and_plays_on() {
    if !has_game() {
        return;
    }
    let (file, other) = (File::new("left"), File::new("left-next"));
    // Not Waterloo, whose opening cinematic holds the input for the first minute.
    let recorded = record(&skirmish("Continental", 0, 1), &file, 200);
    let next = waterloo();
    let alone = record(&next, &other, 100);
    let (mut asked, mut stood) = (false, None);
    let left = play(&replaying(&file), 50, &mut |now| {
        if now.frame == 60 {
            let yes = message_box::Then::Control(crate::hud::EXIT);
            let question = message_box::MessageBox::question(None, 0x273b, yes);
            let (layout, size) =
                (question.layout(crate::display::frame(), 0), crate::display::frame());
            let mut points = (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y)));
            let at = points.find(|&(x, y)| {
                let button = question.button_at(&layout, (x as f32, y as f32));
                button.is_some_and(|b| question.answer(b) == yes)
            });
            let (x, y) = at.map(|(x, y)| (x.cast_signed(), y.cast_signed())).expect("a Yes");
            now.session.message = Some(question);
            let button = Button::Left;
            return Some(vec![Event::MouseDown { button, x, y }, Event::MouseUp { button, x, y }]);
        }
        if now.frame == 62 {
            asked = now.session.summary.is_some();
            stood = Some(now.progress().0);
        }
        if now.frame > 62 {
            assert_eq!(Some(now.progress().0), stood, "nothing shown behind the summary");
        }
        (now.frame < 100).then(Vec::new)
    })
    .unwrap();
    assert!(asked && !left.quit, "at the summary: {left:?}");
    assert!(left.failed.is_none() && left.progress.0 < 200, "in the middle: {left:?}");
    assert_eq!(record(&next, &other, 100), alone, "another game, as if nothing was watched");
    watch_plainly(&file, &recorded, 200);
}

/// Shift with the keypad's + and −: a minute on runs there within a frame per forty ticks, a
/// minute back starts the recording again and runs to where it was asked, and the whole goes
/// on to the recorded game's end, every checksum agreeing.
#[test]
fn a_watcher_seeks_both_ways() {
    if !has_game() {
        return;
    }
    let file = File::new("sought");
    let recorded = record(&skirmish("Continental", 0, 1), &file, 1800);
    let shifted = |code: u8| {
        let (shift, pressed) = (Event::KeyDown(platform::KEY_SHIFT), key(scanned(code)));
        [&[shift][..], &pressed, &[Event::KeyUp(platform::KEY_SHIFT)]].concat()
    };
    let (mut asked, mut reached, mut back) = (Vec::new(), Vec::new(), Vec::new());
    let mut pressed = 0;
    let watched = play(&replaying(&file), 50, &mut |now| {
        let (played, _) = now.progress();
        if now.over() {
            return None;
        }
        match asked.len() {
            0 if played >= 100 => {
                asked.push(played);
                pressed = now.frame;
                return Some(shifted(KEYPAD_PLUS));
            }
            1 if played >= asked[0] + 1200 => {
                reached.push((now.frame, played));
                asked.push(played);
                return Some(shifted(KEYPAD_MINUS));
            }
            // Back at the start, then forty ticks a frame to the turn asked for, where it stops.
            2 if played < asked[1] => back.push(played),
            _ => {}
        }
        Some(Vec::new())
    })
    .unwrap();
    assert_eq!(asked.len(), 2, "on and back: {asked:?} {reached:?}");
    let target = asked[1] - 1200;
    let at = back.iter().position(|p| *p == target).expect("a minute back, exactly");
    assert!(back[..=at].windows(2).all(|w| w[1] - w[0] <= 40), "forty a frame: {back:?}");
    assert_eq!(back.get(at + 1), Some(&(target + 1)), "then a tick a frame again");
    // The key's own frame runs forty already: 1200 ticks are there thirty frames on.
    assert_eq!(reached[0].0, pressed + 30, "a minute on in thirty frames: {reached:?}");
    assert_eq!(watched.failed, None, "every checksum agreed");
    assert_eq!(watched.progress, (1800, 1800), "the whole recording");
    assert_eq!((watched.tick, watched.checksum), (recorded.tick, recorded.checksum), "its end");
}
