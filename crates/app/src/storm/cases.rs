//! What storms crashed on, each shrunk to the fewest clicks, through the game's own frame of
//! input (`crate::interact`) over Waterloo.

#![cfg(test)]

use crate::{Playing, hud, select, session, speaker};
use platform::{Button, Event};

/// Waterloo with the main game form and `forms`, for `play`; nothing without the user's files.
fn over_waterloo(
    forms: &[i32],
    play: impl FnOnce(&hud::Dressing<'_>, &mut game::world::World<'_>, &mut Playing<'_, '_>),
) {
    let root = super::folder::root();
    let scenario =
        root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
    if !scenario.exists() || !root.join("game/data/textures").exists() {
        eprintln!("no game data; skipping");
        return;
    }
    let mut simulation = crate::sim::Sim::from_path(&root, scenario.to_str().unwrap()).unwrap();
    let mut world = simulation.world().unwrap();
    let terrain = [[0u8; 3]];
    let panels = Some(hud::Hud::load(&root, hud::IN_GAME_FORM).unwrap());
    let mut dressing = hud::Dressing::new(panels, &terrain, &[]);
    dressing.buttons = Some(crate::panel::Buttons::load(&root).unwrap());
    for form in forms {
        dressing.forms.insert(*form, hud::Hud::load(&root, *form).unwrap());
    }
    let first = world.units().iter().find(|u| u.owner == 1).map(|u| (u.x, u.y)).unwrap();
    let mut camera = view::scene::Camera::perspective(first, 0.0, 1.0);
    let mut selection = select::Selection::new(1);
    selection.outbox = Some(Vec::new());
    let mut session = session::Session::new();
    let bank = Vec::new();
    let mut speaker = speaker::Speaker::new(&bank, true);
    let mut playing = Playing {
        camera: &mut camera,
        selection: &mut selection,
        session: &mut session,
        speaker: &mut speaker,
    };
    play(&dressing, &mut world, &mut playing);
}

/// A click of `button` at `(x, y)`.
fn click(button: Button, (x, y): (i32, i32)) -> [Event; 2] {
    [Event::MouseDown { button, x, y }, Event::MouseUp { button, x, y }]
}

/// Back on the briefing before play leaves for the menus: it ended the game on an assertion.
#[test]
fn back_on_the_briefing_leaves() {
    over_waterloo(&[hud::BRIEFING_FORM], |dressing, world, playing| {
        playing.session.open = Some(hud::BRIEFING_FORM);
        playing.session.briefing.before_play = true;
        playing.session.flow_source = Some(crate::game_flow::Source::Scenario);
        let form = &dressing.forms[&hud::BRIEFING_FORM];
        let size = crate::display::frame();
        let at = form.storm_place(hud::BRIEFING_BACK, size).expect("a Back button");
        crate::interact(&click(Button::Left, at), dressing, (world, None), playing);
        assert!(playing.session.quit && playing.session.leave_to.is_some(), "back to the menus");
    });
}

/// The setup screen draws, its drop-downs open and closed, in a window dragged as small as it
/// goes: the boxes' rectangles folded over.
#[test]
fn the_setup_screen_draws_in_a_small_window() {
    let options = std::env::temp_dir().join(format!("ee-storm-setup-{}.cfg", std::process::id()));
    let Some(mut menus) = crate::menus::Menus::load_with(&super::folder::root(), 1, &options)
    else {
        eprintln!("no game data; skipping");
        return;
    };
    menus.showing = crate::menus::SETUP_FORM;
    for size in [(320u32, 240u32), (321, 241), (400, 900), (1280, 300), (800, 600)] {
        let mut pixels = vec![0u32; (size.0 * size.1) as usize];
        let mut canvas = view::interface::Canvas::new(&mut pixels);
        for at in menus.current().storm_combos(size) {
            for _ in 0..2 {
                menus.dress_setup();
                assert!(menus.setup_frame(&click(Button::Left, at), size, &mut canvas).is_none());
            }
        }
    }
}

/// A hurricane selected shows a status box with no name, its string being empty: it ended the
/// game.
#[test]
fn a_hurricane_has_no_name_to_show() {
    const HURRICANE: u16 = 182;
    over_waterloo(&[], |dressing, world, _| {
        let (x, y) = world.units().iter().find(|u| u.owner == 1).map(|u| (u.x, u.y)).unwrap();
        let spawned = (0..40u8).find_map(|n| {
            world.spawn(1, HURRICANE, x + f32::from(n % 7), y + f32::from(n / 7), None).ok()
        });
        let hurricane = spawned.expect("room for a hurricane");
        let panels = dressing.panels.as_ref().unwrap();
        let mut pixels = vec![0u32; 800 * 600];
        let mut canvas = view::interface::Canvas::new(&mut pixels);
        let shown = ("", None, 1, None);
        panels.draw_unit_info(world, &[hurricane], shown, (800, 600), &mut canvas);
    });
}
