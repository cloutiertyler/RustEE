//! The civilization chooser opening by itself, five minutes into a LAN game, from end to end: two
//! people meet in a room and play the game it starts, each through the app's own frame (its input,
//! its network, its lines, its forms), until the host's clock says the purchase is over.

use super::person::Person;
use super::*;
use crate::hud::Dressing;
use game::civilization_timer::END_MS;
use platform::{Button, Event};

/// The left button going down and up at shares of the frame.
fn click(across: f32, down: f32) -> [Event; 2] {
    let (width, height) = crate::display::frame();
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "a pixel")]
    let (x, y) = ((width as f32 * across) as i32, (height as f32 * down) as i32);
    let button = Button::Left;
    [Event::MouseDown { button, x, y }, Event::MouseUp { button, x, y }]
}

/// Two people and a computer player meet in a room left as it opens and play for five minutes
/// without touching the Civilization Builder's button. The host's clock warns both twice, and at
/// 5:00 the predefined civilizations open by themselves on both, once, while the game goes on behind them. Each person then clicks a civilization and OK:
/// both worlds give both people what they chose, the form does not open again, and the
/// worlds' checksums agree wherever both machines' frames end on one tick.
#[test]
fn the_chooser_opens_by_itself_at_five_minutes() {
    if data() {
        play_past_the_purchase(0, crate::predefined_civ::FORM);
    }
}

/// The same game with custom civilizations allowed opens the Civilization Builder instead.
#[test]
fn the_builder_opens_by_itself_at_five_minutes() {
    if data() {
        play_past_the_purchase(1, crate::civ_builder::BUILDER_FORM);
    }
}

/// The game of the tests above, with the room's custom civilizations box at `custom`, until
/// `form` has opened on both machines; the predefined civilizations are then chosen from.
fn play_past_the_purchase(custom: i32, form: i32) {
    let options = vec![(room::CUSTOM_CIVILIZATIONS, custom)];
    let table = Table { people: 2, computers: 1, options, ..Table::default() };
    let Some(started) = meet(&table) else { return };
    let mut machines: Vec<Machine> = started.iter().map(Machine::of).collect();
    let words: Vec<_> = machines.iter().map(|m| m.options.start_arguments()).collect();
    let (mut worlds, mut computers) = (Vec::new(), Vec::new());
    for machine in &mut machines {
        let Machine { options, sim, data, script } = machine;
        let setup = crate::computer_setup(sim);
        let mut world = sim.world().unwrap();
        let sides = (Some(&mut *world), data.as_ref(), Some(setup));
        computers.push(crate::scenario_players(sides, script.as_mut(), options).unwrap().0);
        worlds.push(world);
    }
    let terrain = [[0u8; 3]];
    let panels = crate::hud::Hud::load(&here(), crate::hud::IN_GAME_FORM).unwrap();
    let dressing = Dressing::new(Some(panels), &terrain, &[]);
    let bank = Vec::new();
    let (mut people, mut files) = (Vec::new(), Vec::new());
    for (at, (started, world)) in started.into_iter().zip(&worlds).enumerate() {
        let mut person = Person::of(started, world, &bank);
        let (file, recorder) =
            recorded::recorder((custom.unsigned_abs().into(), at), (world, None), &words[at]);
        person.session.tape = crate::tape::Tape::Record(recorder);
        files.push(file);
        people.push(person);
    }
    let mut still = Still::default();
    let mut sums: BTreeMap<u32, u32> = BTreeMap::new();
    let mut compared = 0;
    let mut opened: [Option<u32>; 2] = [None; 2];
    let mut closed: [Option<u32>; 2] = [None; 2];
    // Each person's frames since they began to click: the list in the first, OK in the second.
    let mut clicks = [0_u32; 2];
    for frame in 0..12_000_u32 {
        let ticks: Vec<u32> = worlds.iter().map(|w| w.tick()).collect();
        assert!(frame < 11_999, "at {ticks:?}, opened {opened:?}, closed {closed:?}");
        still.wait(&worlds);
        for at in 0..2 {
            let (person, world) = (&mut people[at], &mut worlds[at]);
            let before = world.tick();
            // Half a minute after it opened, a line of the list (Assyrian Empire for the host,
            // Byzantine Rome for the guest), and then OK.
            let since = opened[at].filter(|_| closed[at].is_none()).map(|o| before - o);
            let mut events: Vec<Event> = Vec::new();
            if form == crate::predefined_civ::FORM && since.is_some_and(|ticks| ticks >= 600) {
                clicks[at] += 1;
                match clicks[at] {
                    1 => events.extend(click(0.15, if at == 0 { 0.1417 } else { 0.1883 })),
                    2 => events.extend(click(0.5, 0.868)),
                    _ => {}
                }
                assert!(clicks[at] < 50, "person {at} clicked OK in vain, at tick {before}");
            }
            person.frame(&events, &dressing, world, computers[at].as_mut());
            let shows = person.session.open == Some(form);
            let other = person.session.open.filter(|_| !shows);
            assert_eq!(other, None, "no other form, at tick {}", world.tick());
            // Drawn as it opens and while it is clicked, not for the half minute between.
            if shows && (opened[at].is_none() || clicks[at] > 0) {
                let pixels = person.draw();
                if opened[at].is_none() {
                    opened[at] = Some(world.tick());
                    // By the game's clock: the room's speed makes a tick 75 ms, not 50.
                    let now = world.now_milliseconds();
                    assert!(now > END_MS && now < END_MS + 5000, "person {at} at {now} ms");
                    let expired = world.civilization_timer().run_count();
                    assert_eq!(expired, 3, "two warnings and the end");
                    let file = here().join(format!("game/compare/port-{form}-lan-{at}.bmp"));
                    crate::hud::tests::save_bmp(&file, crate::display::frame(), &pixels);
                }
            } else if !shows && opened[at].is_some() && closed[at].is_none() {
                closed[at] = Some(world.tick());
            }
            if world.tick() == before {
                continue;
            }
            let counters = OriginalCounters::default();
            let sum = world.original_checksum(counters);
            if let Some(first) = sums.insert(world.tick(), sum) {
                assert_eq!(first, sum, "person {at} at tick {}", world.tick());
                compared += 1;
            }
        }
        // How many ticks a frame plays depends on the machine, so the game goes on until
        // enough of them were compared, here and below.
        if custom == 1 && compared > 300 && opened.iter().all(Option::is_some) {
            break;
        }
        let last = closed.iter().flatten().max().filter(|_| closed.iter().all(Option::is_some));
        if compared > 300 && last.is_some_and(|last| worlds.iter().all(|w| w.tick() > last + 200)) {
            break;
        }
    }
    eprintln!("opened {opened:?}, closed {closed:?}, {compared} ticks compared");
    assert!(compared > 300, "compared at {compared} ticks");
    if custom == 1 {
        return;
    }
    for at in 0..2 {
        for player in [1, 2] {
            assert!(worlds[at].civilizations().bought(player), "player {player}'s, at {at}");
        }
        let person = &mut people[at];
        assert!(person.session.civ.closed(), "the choice is made");
        let root = here();
        let again = (person.selection.player, &mut person.session);
        assert!(!crate::civ_in_game::open(&root, &worlds[at], again), "once");
    }
    let powers = |w: usize, p: u8| worlds[w].civilizations().record(p).powers().to_vec();
    assert_eq!((powers(0, 1), powers(0, 2)), (powers(1, 1), powers(1, 2)), "the same choices");
    assert_ne!(powers(0, 1), powers(0, 2), "each their own");
    // Each recording, taken by the app's own frame, plays back to its person's last world.
    drop(people);
    for (at, file) in files.iter().enumerate() {
        let computers = computers[at].as_mut();
        let all = lockstep::Scenario { computers, triggers: None, events: None };
        let sum = lockstep::Players::checksum(&all, &worlds[at]);
        recorded::watch(at, file, (worlds[at].tick(), sum));
    }
}
