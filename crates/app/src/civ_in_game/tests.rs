//! Tests of the Civilization Builder over a game, on the user's data; skipped without it.

use super::{State, frame, input, open, shows};
use crate::civ_builder::{ACCEPT_BUTTON, BUILDER_FORM, EXIT_BUTTON};
use crate::menus::Outcome;
use crate::select::Selection;
use crate::session::Session;
use std::path::PathBuf;

/// The repository root, when the user's game data is there.
fn root() -> Option<PathBuf> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let found = root.join(crate::skirmish::SCRIPTS).exists()
        && root.join("game/data/civilizations").exists()
        && root.join("game/data/db").exists();
    if !found {
        eprintln!("no game data; skipping");
    }
    found.then_some(root)
}

/// A generated game with the custom civilizations option `custom`, for its world.
fn game(root: &std::path::Path, custom: bool) -> crate::sim::Sim {
    let choices = crate::skirmish::choices(root).unwrap();
    let setup = crate::setup::Setup::new(choices.clone(), 2026);
    let skirmish = crate::skirmish::build(root, &setup.settings, &choices).unwrap();
    let mut sim = crate::sim::Sim::generated(root, skirmish).unwrap();
    sim.set_custom_civilizations(custom);
    sim
}

/// Presses `control` on the open form, and the frame after takes what it decided.
pub(super) fn press(
    control: u32,
    world: &mut game::world::World<'_>,
    (selection, session): (&mut Selection, &mut Session),
) {
    let mut flow = session.civ.flow.borrow_mut().take().expect("an open builder");
    assert_eq!(flow.menus.press(control), Outcome::Stay);
    *session.civ.flow.borrow_mut() = Some(flow);
    input(&[], world, (selection, session));
}

/// Without custom civilizations the button blinks from the start and opens the predefined
/// civilizations, once; OK buys the one chosen by a request and a purchase, and the person's
/// civilization takes its name.
#[test]
fn a_predefined_civilization_is_bought_once() {
    let Some(root) = root() else { return };
    let mut sim = game(&root, false);
    let mut world = sim.world().unwrap();
    let (mut selection, mut session) = (Selection::new(1), Session::new());
    assert_eq!(frame(&mut world, None, (&mut selection, &mut session)), None);
    assert!(session.civ.blink(session.now_ms()).is_some(), "the button blinks");
    assert!(open(&root, &world, (1, &mut session)));
    assert_eq!(session.open, Some(crate::predefined_civ::FORM));
    assert!(session.civ.blink(0).is_none() && session.civ.closed(), "seen");
    let folder = crate::predefined_civ::folder(&root);
    {
        let mut flow = session.civ.flow.borrow_mut();
        let tools = &mut flow.as_mut().unwrap().menus.tools;
        let (catalog, screen) = (tools.catalog.as_ref(), tools.predefined.as_mut());
        screen.unwrap().select(1, (catalog.unwrap(), &folder)).unwrap();
    }
    press(crate::predefined_civ::OK, &mut world, (&mut selection, &mut session));
    assert!(!shows(session.open), "closed");
    for _ in 0..3 {
        world.step();
        frame(&mut world, None, (&mut selection, &mut session));
    }
    assert!(world.civilizations().bought(1), "bought");
    assert!(world.civilizations().record(1).powers().len() > 3, "its bonuses");
    assert!(!session.labels.get(&1).unwrap().1.is_empty(), "its name");
    assert!(!open(&root, &world, (1, &mut session)), "once");
}

/// With custom civilizations the builder opens on the person's points: a bonus picked and
/// accepted is bought for its price; opened again it only shows the civilization, its lists
/// locked, and Exit sends nothing.
#[test]
fn the_builder_spends_the_persons_points() {
    let Some(root) = root() else { return };
    let mut sim = game(&root, true);
    let mut world = sim.world().unwrap();
    let (mut selection, mut session) = (Selection::new(1), Session::new());
    frame(&mut world, None, (&mut selection, &mut session));
    let points = world.civilization_points(1);
    let bought = world.civilizations().record(1).powers().to_vec();
    let held = bought.len();
    assert!(open(&root, &world, (1, &mut session)));
    assert_eq!(session.open, Some(BUILDER_FORM));
    let price = {
        let mut flow = session.civ.flow.borrow_mut();
        let tools = &mut flow.as_mut().unwrap().menus.tools;
        let catalog = tools.catalog.as_ref().unwrap();
        let builder = &mut tools.session.as_mut().unwrap().builder;
        let codes: Vec<u16> = (0..6).flat_map(|group| catalog.shown_codes(group)).collect();
        let priced = |c: &&u16| builder.cost(catalog, **c) > 0 && !bought.contains(*c);
        let code = *codes.iter().find(priced).unwrap();
        assert!(builder.buy(catalog, code), "affordable");
        let price = builder.spent();
        assert!(!tools.session.as_ref().unwrap().game.unwrap().locked, "the first time");
        price
    };
    press(ACCEPT_BUTTON, &mut world, (&mut selection, &mut session));
    for _ in 0..3 {
        world.step();
        frame(&mut world, None, (&mut selection, &mut session));
    }
    assert_eq!(world.civilizations().record(1).powers().len(), held + 1, "one more bonus");
    assert_eq!(world.civilization_points(1), points - price, "paid");
    assert!(open(&root, &world, (1, &mut session)), "to look at it");
    {
        let flow = session.civ.flow.borrow();
        let shown = flow.as_ref().unwrap().menus.tools.session.as_ref().unwrap();
        assert!(shown.game.unwrap().locked, "no more picks");
        assert_eq!(shown.builder.points_left(), Some(points - price));
        assert!(shown.builder.points_spent() >= price, "with what the civilization held");
    }
    press(EXIT_BUTTON, &mut world, (&mut selection, &mut session));
    assert!(!shows(session.open) && session.civ.asked.is_none(), "nothing sent");
}

/// A loaded game whose person has already looked at its civilization, but bought nothing, does
/// not ask again: the flags come back as saved (`+0xb45`, `+0xb46`) and are the next save's. One
/// saved before it looked still asks.
#[test]
fn a_loaded_game_asks_only_once() {
    let Some(root) = root() else { return };
    let mut sim = game(&root, false);
    let mut world = sim.world().unwrap();
    assert!(!world.civilizations().bought(1), "nothing bought");
    for (flags, asks) in [([1, 1], false), ([1, 0], true), ([0, 0], true)] {
        let (mut selection, mut session) = (Selection::new(1), Session::new());
        session.civ.restore(flags);
        frame(&mut world, None, (&mut selection, &mut session));
        assert_eq!(session.players.purchase_window, flags, "for the next save");
        assert_eq!(session.civ.closed(), !asks);
        let opened = open(&root, &world, (1, &mut session));
        assert_eq!(opened, asks, "the predefined civilizations open once: {flags:?}");
    }
}

/// Points a trigger gives make the button blink again with their sound, and the game's end
/// stops it.
#[test]
fn points_given_blink_the_button() {
    let Some(root) = root() else { return };
    let mut sim = game(&root, true);
    let mut world = sim.world().unwrap();
    let (mut selection, mut session) = (Selection::new(1), Session::new());
    session.civ = State { closed: true, ..State::default() };
    frame(&mut world, None, (&mut selection, &mut session));
    session.civ.set_blinking(false, 0);
    assert_eq!(frame(&mut world, None, (&mut selection, &mut session)), None);
    assert!(session.civ.blink(0).is_none());
    world.add_civilization_points(1, 25);
    let sound = frame(&mut world, None, (&mut selection, &mut session));
    assert_eq!(sound, Some(super::POINTS_SOUND));
    assert!(session.civ.blink(session.now_ms()).is_some(), "it asks to be spent");
    session.presentation.end(true);
    frame(&mut world, None, (&mut selection, &mut session));
    assert!(session.civ.blink(0).is_none(), "not once it is decided");
}
