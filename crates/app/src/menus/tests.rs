//! Tests of the menus on the user's interface databases and campaigns, skipped without them.

use super::{Menus, Outcome};
use platform::{Button, Event};

/// A file of the test's own for the options, never the user's `game/options.txt`: under the
/// system's temporary folder, named by the process and the test, and removed first.
pub(super) fn options(test: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("ee-options-{}-{test}.txt", std::process::id()));
    let _ = std::fs::remove_file(&path);
    assert!(!path.exists(), "a fresh file");
    assert!(!path.ends_with(crate::preferences::PATH), "not the user's options");
    path
}

/// The menus over the user's data, with options in the test's own file.
fn menus(seed: u32, test: &str) -> Option<Menus> {
    Menus::load_with(&root(), seed, &options(test))
}

pub(super) fn root() -> std::path::PathBuf {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    assert!(root.is_absolute(), "the manifest's folder is absolute");
    assert!(root.ends_with("../.."), "the workspace above the crate");
    root
}

/// Control `position`'s place on an 800 × 600 screen, read from the user's `dbuicontrols` and
/// laid out as the menus lay it out.
fn place_of(position: u32) -> Option<view::layout::Rectangle> {
    use db::generated::dbuicontrols::{RECORD_BYTES, Row};
    let bytes = std::fs::read(root().join("game/data/db/dbuicontrols.dat")).ok()?;
    let table = db::Table::parse(&bytes, RECORD_BYTES).ok()?;
    let row = table.record(position).and_then(Row::new)?;
    let screen = view::layout::Rectangle { left: 0.0, top: 0.0, right: 800.0, bottom: 600.0 };
    let place = crate::hud::layout_of_control(&row).place(&screen, false);
    assert!(place.right >= place.left, "a control with a width");
    assert!(place.bottom >= place.top, "and a height");
    Some(place)
}

/// The middle of control `position`'s place.
pub(super) fn centre_of(position: u32) -> Option<(i32, i32)> {
    let place = place_of(position)?;
    #[allow(clippy::cast_possible_truncation, reason = "on screen")]
    let centre =
        (((place.left + place.right) * 0.5) as i32, ((place.top + place.bottom) * 0.5) as i32);
    assert!((0..800).contains(&centre.0), "on the screen across");
    assert!((0..600).contains(&centre.1), "and down");
    Some(centre)
}

/// Single Player leads to its menu, Play Scenario to the scenario screen listing the
/// install's scenarios, Load starts the selected one (and nothing with none selected),
/// Cancel and Main Menu go back; Exit Game asks to quit.
#[test]
fn the_menus_lead_and_return() {
    let Some(mut menus) = menus(1, "the_menus_lead_and_return") else {
        eprintln!("no game data; skipping");
        return;
    };
    assert_eq!(menus.showing, crate::hud::MAIN_MENU_FORM);
    assert_eq!(menus.press(super::SINGLE_PLAYER), Outcome::Stay);
    assert_eq!(menus.showing, super::SINGLE_PLAYER_FORM);
    assert!(menus.current().has_backgrounds());
    assert_eq!(menus.press(super::PLAY_SCENARIO), Outcome::Stay);
    assert_eq!(menus.showing, super::SCENARIO_FORM, "the scenario screen");
    assert!(!menus.scenarios.is_empty(), "the install's scenarios are listed");
    assert_eq!(menus.press(super::LOAD_SCENARIO), Outcome::Stay, "nothing selected");
    assert!(menus.list.select(0), "the first scenario");
    let chosen = menus.scenarios[0].clone();
    assert_eq!(menus.press(super::LOAD_SCENARIO), Outcome::Start(chosen));
    // The list draws a row per scenario that fits, the selected one highlighted.
    let mut pixels = vec![0u32; 800 * 600];
    menus.current().draw(800, 600, false, &mut view::interface::Canvas::new(&mut pixels));
    let rows = menus.list_frame(
        &[],
        ((0, 0), 0),
        (800, 600),
        &mut view::interface::Canvas::new(&mut pixels),
    );
    assert!(rows > 0, "rows are drawn");
    assert_eq!(menus.press(super::CANCEL_SCENARIO), Outcome::Stay);
    assert_eq!(menus.showing, super::SINGLE_PLAYER_FORM, "back to single player");
    // Load Saved Game lists the original's saved games on the same screen, and Load starts
    // the one selected (the game runs it with `--saved-game`).
    assert_eq!(menus.press(super::LOAD_SAVED_GAME), Outcome::Stay);
    assert_eq!(menus.showing, super::SAVED_FORM, "the saved game screen, listing saves");
    assert!(menus.list.selected().is_none(), "nothing selected");
    let ees = |p: &std::path::PathBuf| p.extension().is_some_and(|e| e == "ees");
    assert!(menus.scenarios.iter().all(ees), "saved games only");
    assert_eq!(menus.press(super::SAVED_LOAD), Outcome::Stay, "nothing selected");
    if menus.list.select(0) {
        let chosen = menus.scenarios[0].clone();
        assert_eq!(menus.press(super::SAVED_LOAD), Outcome::Start(chosen));
    }
    assert_eq!(menus.press(super::SAVED_CANCEL), Outcome::Stay);
    assert_eq!(menus.showing, super::SINGLE_PLAYER_FORM, "Cancel pops back to the menu");
    assert_eq!(menus.press(super::PLAY_SCENARIO), Outcome::Stay);
    assert!(menus.scenarios.iter().all(|p| !ees(p)), "scenarios again");
    assert_eq!(menus.press(super::CANCEL_SCENARIO), Outcome::Stay);
    assert_eq!(menus.press(super::BACK_TO_MAIN), Outcome::Stay);
    assert_eq!(menus.showing, crate::hud::MAIN_MENU_FORM);
    assert_eq!(menus.press(crate::hud::EXIT_GAME), Outcome::Quit, "Exit Game quits");
}

/// The scenario screen's list scrolls by the wheel over it and by its scroll bar, within its
/// first and last pages, and a scrolled click selects the line under it.
#[test]
fn the_scenario_list_scrolls() {
    let Some(mut menus) = menus(1, "the_scenario_list_scrolls") else {
        eprintln!("no game data; skipping");
        return;
    };
    menus.press(super::SINGLE_PLAYER);
    menus.press(super::PLAY_SCENARIO);
    if !menus.list.scrolls() {
        eprintln!("the scenarios fit one page; skipping");
        return;
    }
    let mut pixels = vec![0u32; 800 * 600];
    let Some(over) = centre_of(super::LIST_CONTROL) else { return };
    let toward = Event::Wheel { delta_y_thousandths: -1000, precise: false };
    menus.list_frame(
        &[toward],
        (over, 0),
        (800, 600),
        &mut view::interface::Canvas::new(&mut pixels),
    );
    assert_eq!(menus.list.top(), 1, "a line a turn");
    let away = Event::Wheel { delta_y_thousandths: 3000, precise: false };
    for frame in 0..5 {
        menus.list_frame(
            &[away],
            (over, frame),
            (800, 600),
            &mut view::interface::Canvas::new(&mut pixels),
        );
    }
    assert_eq!(menus.list.top(), 0, "not above the first line");
    menus.list_frame(
        &[toward],
        ((0, 0), 0),
        (800, 600),
        &mut view::interface::Canvas::new(&mut pixels),
    );
    assert_eq!(menus.list.top(), 0, "the wheel away from the list does nothing");
    // The bar's bottom arrow: a line at the press, held to the end.
    let form = menus.form(super::SCENARIO_FORM).unwrap();
    let (place, ..) = form.list_place((800, 600)).unwrap();
    #[allow(clippy::cast_possible_truncation, reason = "on screen")]
    let arrow = ((place.right - 10.0) as i32, (place.bottom - 10.0) as i32);
    let down = Event::MouseDown { button: Button::Left, x: arrow.0, y: arrow.1 };
    menus.list_frame(
        &[down],
        (arrow, 1000),
        (800, 600),
        &mut view::interface::Canvas::new(&mut pixels),
    );
    assert_eq!(menus.list.top(), 1, "the arrow steps");
    assert_eq!(menus.list.selected(), None, "the bar's press selects nothing");
    menus.list_frame(
        &[],
        (arrow, 1_000_000),
        (800, 600),
        &mut view::interface::Canvas::new(&mut pixels),
    );
    assert_eq!(menus.list.top(), menus.list.range().min(1 + 64), "held, it repeats");
    let up = Event::MouseUp { button: Button::Left, x: arrow.0, y: arrow.1 };
    menus.list_frame(
        &[up],
        (arrow, 1_000_001),
        (800, 600),
        &mut view::interface::Canvas::new(&mut pixels),
    );
    assert_eq!(menus.list.selected(), None, "the release selects nothing");
    assert!(menus.list.top() <= menus.list.range(), "within the scroll");
}

/// Play Campaign opens the play campaign form; a campaign's button opens the campaign screen
/// on its scenarios with the first selected and the campaign's description shown; Start Game starts
/// that scenario, written out under `game/`; Back returns.
#[test]
fn a_campaign_leads_to_its_first_scenario() {
    let Some(mut menus) = menus(1, "a_campaign_leads_to_its_first_scenario") else {
        eprintln!("no game data; skipping");
        return;
    };
    let (button, name) = crate::campaigns::BUTTONS[0];
    let archive = root().join(crate::campaigns::FOLDER).join(format!("{name}.ssa"));
    if !archive.exists() || menus.form(super::CAMPAIGN_FORM).is_none() {
        eprintln!("no campaigns; skipping");
        return;
    }
    menus.press(super::SINGLE_PLAYER);
    assert_eq!(menus.press(super::PLAY_CAMPAIGN), Outcome::Stay);
    assert_eq!(menus.showing, super::PLAY_CAMPAIGN_FORM, "the play campaign form");
    // Pointing at a campaign's button describes it, and the text stays after (005d1c1c).
    let size = (800u32, 600u32);
    let mut colour = vec![0u32; 800 * 600];
    let mut canvas = view::interface::Canvas::new(&mut colour);
    assert!(!menus.campaign_hover((5, 5), size, &mut canvas), "nothing pointed at yet");
    assert!(menus.campaign_hover((200, 120), size, &mut canvas), "the Greeks described");
    assert!(menus.campaign_hover((5, 5), size, &mut canvas), "and the text stays");
    let (pointed, text) = menus.pointed_campaign.clone().expect("a campaign");
    assert!(pointed == button && text.contains("Ancient Greece"), "{text}");
    assert_eq!(menus.press(button), Outcome::Stay);
    assert_eq!(menus.showing, super::CAMPAIGN_FORM, "the campaign screen");
    let campaign = menus.campaign.as_ref().expect("the campaign loaded");
    assert!((6..=8).contains(&campaign.scenarios.len()), "its scenarios");
    let first = campaign.scenarios[0].clone();
    assert_eq!(menus.campaign_list.selected(), Some(0), "the first selected");
    assert_eq!(menus.introduction, campaign.description, "the campaign's description shown");
    let mut pixels = vec![0u32; 800 * 600];
    menus.current().draw(800, 600, false, &mut view::interface::Canvas::new(&mut pixels));
    let rows = menus.list_frame(
        &[],
        ((0, 0), 0),
        (800, 600),
        &mut view::interface::Canvas::new(&mut pixels),
    );
    assert!(rows > 0, "the scenarios are listed");
    let Outcome::Start(path) = menus.press(super::START_CAMPAIGN_SCENARIO) else {
        panic!("Start Game starts the selected scenario");
    };
    assert!(path.ends_with(&first), "the first scenario: {}", path.display());
    let bytes = std::fs::read(&path).unwrap();
    assert!(scenario::Scenario::parse(&bytes).is_ok(), "a scenario the game loads");
    assert_eq!(menus.press(super::CAMPAIGN_BACK), Outcome::Stay);
    assert_eq!(menus.showing, super::PLAY_CAMPAIGN_FORM);
    assert_eq!(menus.press(super::BACK_TO_SINGLE_PLAYER), Outcome::Stay);
    assert_eq!(menus.showing, super::SINGLE_PLAYER_FORM);
}

/// Game Settings opens the settings screen on the video tab; the audio tab shows the volume
/// sliders; a drag of the sound slider and a click on Music Off change the options, Cancel
/// drops them and OK keeps them (written under `game/` and read back); Restore Defaults puts
/// the records' starts back. The constants match the user's records.
#[test]
fn the_settings_apply() {
    use crate::preferences::{Preferences, SOUND_SLIDER};
    // The test's own options file, starting from the defaults: the user's `game/options.txt`
    // is never read or written, so concurrent runs cannot leave their settings in it.
    let file = options("the_settings_apply");
    let Some(mut menus) = Menus::load_with(&root(), 1, &file) else {
        eprintln!("no game data; skipping");
        return;
    };
    let Some(form) = menus.form(super::SETTINGS_FORM) else { return };
    assert_eq!(form.widgets.slider(SOUND_SLIDER), Some(Preferences::default().sound));
    assert_eq!(form.widgets.slider(crate::preferences::SIDE_SCROLL_SLIDER), Some(200));
    assert_eq!(form.widgets.slider(crate::preferences::GRAB_SCROLL_SLIDER), Some(50));
    assert_eq!(menus.press(super::GAME_SETTINGS), Outcome::Stay);
    assert_eq!(menus.showing, super::SETTINGS_FORM, "the settings screen");
    let size = (800, 600);
    let (Some(audio), Some(off), Some(slider)) = (
        centre_of(crate::preferences::AUDIO_TAB),
        centre_of(crate::preferences::MUSIC_OFF),
        centre_of(SOUND_SLIDER),
    ) else {
        return;
    };
    let click = |(x, y): (i32, i32)| {
        [
            Event::MouseDown { button: Button::Left, x, y },
            Event::MouseUp { button: Button::Left, x, y },
        ]
    };
    menus.settings_frame(&click(off), size);
    let form = menus.form(super::SETTINGS_FORM).unwrap();
    assert_eq!(form.widgets.checked(crate::preferences::MUSIC_OFF), Some(false), "hidden");
    menus.settings_frame(&click(audio), size);
    menus.settings_frame(&click(off), size);
    let form = menus.form(super::SETTINGS_FORM).unwrap();
    assert_eq!(form.widgets.checked(crate::preferences::MUSIC_OFF), Some(true), "music off");
    // Drag the sound slider's thumb, at the right end, to the left end.
    let Some(track) = place_of(SOUND_SLIDER) else { return };
    let (_, y) = slider;
    #[allow(clippy::cast_possible_truncation, reason = "on screen")]
    let (thumb_x, left) =
        ((track.right - (track.bottom - track.top) * 0.5) as i32, track.left as i32);
    let drag = [
        Event::MouseDown { button: Button::Left, x: thumb_x, y },
        Event::MouseMoved { x: left - 50, y },
        Event::MouseUp { button: Button::Left, x: left - 50, y },
    ];
    menus.settings_frame(&drag, size);
    let form = menus.form(super::SETTINGS_FORM).unwrap();
    let read = Preferences::read(form, &Preferences::default());
    assert!(!read.music_on, "music off read");
    assert_eq!(read.sound, 0, "the sound slider dragged to its start");
    assert_eq!(menus.press(crate::preferences::CANCEL), Outcome::Stay);
    assert_eq!(menus.showing, crate::hud::MAIN_MENU_FORM, "Cancel returns");
    assert_eq!(menus.preferences, Preferences::load_from(&file), "Cancel keeps nothing");
    menus.press(super::GAME_SETTINGS);
    let form = menus.form(super::SETTINGS_FORM).unwrap();
    read.show(form);
    assert_eq!(menus.press(crate::preferences::OK), Outcome::Stay);
    assert_eq!(Preferences::load_from(&file), read, "OK keeps them");
    menus.press(super::GAME_SETTINGS);
    // Restore Defaults asks first (`EEUIEGSERestoreDefault` 005c6ecb, string 0x2156): a question
    // whose No changes nothing and whose Yes fills the form.
    let before = Preferences::read(menus.form(super::SETTINGS_FORM).unwrap(), &menus.preferences);
    assert_eq!(menus.press(crate::preferences::RESTORE_DEFAULTS), Outcome::Stay);
    assert_eq!(menus.messages.len(), 1, "a question asked");
    assert_eq!(menus.messages[0].mode, crate::message_box::Mode::Question);
    assert_eq!(
        menus.messages[0].answers[0],
        crate::message_box::Then::Control(super::RESTORE_CONFIRMED),
        "Yes restores"
    );
    assert_eq!(menus.messages[0].answers[1], crate::message_box::Then::Close, "No does not");
    let form = menus.form(super::SETTINGS_FORM).unwrap();
    assert_eq!(Preferences::read(form, &menus.preferences), before, "nothing changed yet");
    assert_eq!(menus.press(super::RESTORE_CONFIRMED), Outcome::Stay);
    let form = menus.form(super::SETTINGS_FORM).unwrap();
    let read = Preferences::read(form, &Preferences::default());
    // The options' constructor's (`ApplyDefaultGameSettingsToForm_005c7bca` fills from the
    // defaults at `DAT_009133e8`): music 65, the grab scroll 20.
    let original = Preferences::original();
    assert_eq!(read, Preferences { renderer: read.renderer, ..original }, "the defaults");
    assert_eq!((read.music, read.grab_scroll), (65, 20));
    std::fs::remove_file(&file).unwrap();
}

/// Play Random Map leads from the single-player menu to the setup screen, whose Cancel goes
/// back; the setup screen draws over its form.
#[test]
fn the_setup_screen_opens_and_cancels() {
    let Some(mut menus) = menus(3, "the_setup_screen_opens_and_cancels") else {
        eprintln!("no game data; skipping");
        return;
    };
    if menus.lobby.is_none() {
        eprintln!("no random map scripts; skipping");
        return;
    }
    menus.press(super::SINGLE_PLAYER);
    assert_eq!(menus.press(crate::lobby::PLAY_RANDOM_MAP), Outcome::Stay);
    assert_eq!(menus.showing, super::SETUP_FORM, "the setup screen");
    let mut pixels = vec![0u32; 800 * 600];
    assert!(
        menus.current().draw(800, 600, false, &mut view::interface::Canvas::new(&mut pixels)) > 0,
        "its backgrounds"
    );
    assert_eq!(
        menus.setup_frame(&[], (800, 600), &mut view::interface::Canvas::new(&mut pixels)),
        None,
        "no click, no start"
    );
    assert_eq!(menus.press(crate::lobby::CANCEL), Outcome::Stay);
    assert_eq!(menus.showing, super::SINGLE_PLAYER_FORM, "back to single player");
}

/// Start refused on the setup screen shows the original's message box over it, not a line in
/// the chat area: everyone on one team is one refusal, its box drawn over the form with its OK
/// (`ShowLobbyRefusalMessage_0065c6a9`); while it shows the form takes no clicks, and a release
/// on OK closes it. Saved to `game/compare/port-setup-refusal.bmp` (git-ignored) to look at.
#[test]
fn a_refused_start_shows_a_message_box() {
    let Some(mut menus) = menus(5, "a_refused_start_shows_a_message_box") else {
        eprintln!("no game data; skipping");
        return;
    };
    let Some(lobby) = menus.lobby.as_mut() else { return };
    for slot in 0..crate::setup::FORM_SLOTS {
        lobby.setup.settings.slots[slot].team = 1;
    }
    menus.showing = super::SETUP_FORM;
    let size = (800, 600);
    let (x, y) = centre_of(crate::lobby::START).expect("the Start button");
    let start = [Event::MouseUp { button: Button::Left, x, y }];
    let mut pixels = vec![0u32; 800 * 600];
    let mut canvas = view::interface::Canvas::new(&mut pixels);
    assert_eq!(menus.setup_frame(&start, size, &mut canvas), None, "refused");
    assert_eq!(menus.messages.len(), 1, "one box");
    assert!(!menus.messages[0].text.is_empty(), "the refusal's words");
    menus.current().draw(size.0, size.1, false, &mut canvas);
    menus.setup_frame(&[], size, &mut canvas);
    assert!(menus.draw_message(size, &mut canvas) > 0, "the box drawn");
    let root = root();
    let _ = std::fs::create_dir_all(root.join("game/compare"));
    let mut rgb: Vec<[u8; 3]> = pixels
        .iter()
        .map(|c| {
            let [_, r, g, b] = c.to_be_bytes();
            [r, g, b]
        })
        .collect();
    let image = view::Image { width: 800, height: 600, pixels: &mut rgb };
    let mut file = vec![0u8; view::bmp_bytes(800, 600) as usize];
    view::write_bmp(&image, &mut file);
    std::fs::write(root.join("game/compare/port-setup-refusal.bmp"), &file).unwrap();
    assert!(menus.answer_message(&start, size), "the box takes the click");
    assert_eq!(menus.messages.len(), 1, "a click off OK leaves it");
    let ok = menus.messages[0].layout(size, 0).buttons[0].expect("OK");
    #[allow(clippy::cast_possible_truncation, reason = "on screen")]
    let (x, y) = (((ok.left + ok.right) * 0.5) as i32, ((ok.top + ok.bottom) * 0.5) as i32);
    menus.answer_message(&[Event::MouseUp { button: Button::Left, x, y }], size);
    assert!(menus.messages.is_empty(), "OK closes it");
}

/// The setup screen drawn whole, as the main loop draws it, for a game alone at 1024 × 768,
/// to `game/compare/ui-screens/port-setup-single-1024.bmp` (git-ignored): its picture
/// (`dbuiback` 162), its captions and its rows, with no Ready or PING.
#[test]
fn the_setup_screen_draws_for_comparison() {
    let Some(mut menus) = menus(3, "the_setup_screen_draws_for_comparison") else {
        eprintln!("no game data; skipping");
        return;
    };
    if menus.lobby.is_none() {
        return;
    }
    menus.showing = super::SETUP_FORM;
    let directory = root().join("game/compare/ui-screens");
    std::fs::create_dir_all(&directory).unwrap();
    let size = (1024u32, 768u32);
    menus.dress_setup();
    let mut pixels = vec![0u32; (size.0 * size.1) as usize];
    let mut canvas = view::interface::Canvas::new(&mut pixels);
    let form = menus.current();
    assert!(form.draw(size.0, size.1, false, &mut canvas) > 0, "its picture");
    assert!(form.draw_captions(size, &mut canvas) > 0, "its captions");
    let lobby = menus.lobby.as_ref().unwrap();
    assert!(lobby.draw(form, size, &mut canvas) > 10, "its rows");
    crate::hud::tests::save_bmp(&directory.join("port-setup-single-1024.bmp"), size, &pixels);
}

/// Each plain menu form drawn headless at the two screens the original's screenshots were
/// taken at, for comparing side by side with them (`notes/interface.md` 4.1): the main menu,
/// the single-player menu, the play campaign form and the game settings screen, at 800 × 600 and 1024 × 768, saved to
/// `game/compare/ui-screens/port-form-<form>-<width>.bmp` (git-ignored). Every form writes
/// pixels and draws its captions.
#[test]
fn the_menu_forms_draw_for_comparison() {
    let Some(mut menus) = menus(3, "the_menu_forms_draw_for_comparison") else {
        eprintln!("no game data; skipping");
        return;
    };
    let directory = root().join("game/compare/ui-screens");
    std::fs::create_dir_all(&directory).unwrap();
    let forms = [
        crate::hud::MAIN_MENU_FORM,
        super::SINGLE_PLAYER_FORM,
        super::PLAY_CAMPAIGN_FORM,
        super::SETTINGS_FORM,
    ];
    for form in forms {
        menus.showing = form;
        if form == super::SETTINGS_FORM {
            // Opened as the main menu's button opens it, with its first tab's group showing.
            menus.showing = crate::hud::MAIN_MENU_FORM;
            assert_eq!(menus.press(super::GAME_SETTINGS), Outcome::Stay);
            assert_eq!(menus.showing, form, "the settings screen opened");
        }
        for (width, height) in [(800u32, 600u32), (1024, 768)] {
            let mut pixels = vec![0u32; (width * height) as usize];
            let mut canvas = view::interface::Canvas::new(&mut pixels);
            let written = menus.current().draw(width, height, false, &mut canvas);
            let captions = menus.current().draw_captions((width, height), &mut canvas);
            assert!(written > width * height / 2, "form {form}: most of the screen drawn");
            assert!(captions > 0, "form {form}: its captions");
            let name = format!("port-form-{form}-{width}.bmp");
            crate::hud::tests::save_bmp(&directory.join(name), (width, height), &pixels);
        }
    }
}

/// The forms not reached through the menus' buttons, drawn headless at 1024 × 768 over a grey
/// screen for comparing with the original's screens (`notes/interface.md` 4.1): the game's
/// dialogs (options, diplomacy, chat, briefing, chat log, save, load, the post-game summary) and
/// the setup, campaign and scenario screens, to
/// `game/compare/ui-screens/port-form-<form>-1024.bmp` (git-ignored). Each form writes pixels.
#[test]
fn the_other_forms_draw_for_comparison() {
    let root = root();
    if !root.join("game/data/db/dbuiforms.dat").exists() {
        eprintln!("no game data; skipping");
        return;
    }
    let directory = root.join("game/compare/ui-screens");
    std::fs::create_dir_all(&directory).unwrap();
    let forms = [
        crate::hud::OPTIONS_FORM,
        crate::hud::DIPLOMACY_FORM,
        crate::hud::CHAT_FORM,
        crate::hud::BRIEFING_FORM,
        crate::hud::CHAT_LOG_FORM,
        crate::saves::SAVE_FORM,
        crate::saves::LOAD_FORM,
        crate::summary::SUMMARY_FORM,
        crate::lobby::SETUP_FORM,
        super::CAMPAIGN_FORM,
        super::SCENARIO_FORM,
    ];
    let (width, height) = (1024u32, 768u32);
    for form in forms {
        let hud = crate::hud::Hud::load(&root, form).unwrap();
        let mut pixels = vec![0x0040_4040u32; (width * height) as usize];
        let written =
            hud.draw(width, height, false, &mut view::interface::Canvas::new(&mut pixels));
        hud.draw_captions((width, height), &mut view::interface::Canvas::new(&mut pixels));
        assert!(written > 0, "form {form}: pixels written");
        let name = format!("port-form-{form}-{width}.bmp");
        crate::hud::tests::save_bmp(&directory.join(name), (width, height), &pixels);
    }
}

/// The campaign screen opened as its button opens it (the Greek campaign), drawn as the menus'
/// frame draws it: the campaign's picture under the controls, the scenario list, the shown
/// difficulty label and its combo at the kept difficulty, no progress label. A left click on
/// the combo's row steps the difficulty and a right click steps it back. Written to
/// `game/compare/ui-screens/port-campaign-greeks-1024.bmp`.
#[test]
fn the_campaign_screen_draws_its_picture_and_difficulty() {
    let Some(mut menus) = menus(5, "the_campaign_screen_draws") else {
        eprintln!("no game data; skipping");
        return;
    };
    if !root().join(crate::campaigns::FOLDER).exists() {
        eprintln!("no campaigns; skipping");
        return;
    }
    menus.showing = super::PLAY_CAMPAIGN_FORM;
    menus.press(crate::campaigns::BUTTONS[0].0);
    assert_eq!(menus.showing, super::CAMPAIGN_FORM, "the campaign screen opened");
    assert!(menus.campaign_picture.is_some(), "the Greek picture decoded");
    let campaign = menus.campaign.as_ref().expect("the Greeks loaded");
    assert!(menus.introduction.contains("Ancient Greece"), "the campaign's description shows");
    assert_eq!(campaign.lines()[0], "The Early Helladic Peoples", "listed without its .scn");
    // The 4:3 screen, and the 16:9 one the user's capture of the original was taken at
    // (`original-campaign-greeks.png`, 3840 by 2160).
    for (size, name) in [((1024u32, 768u32), "1024"), ((1024, 576), "1024x576")] {
        let mut pixels = vec![0u32; (size.0 * size.1) as usize];
        let mut canvas = view::interface::Canvas::new(&mut pixels);
        let under = menus.underlay();
        assert!(under.is_some(), "the picture lies under the controls");
        let written = menus.current().draw_over(size.0, size.1, (false, under), &mut canvas);
        assert!(written >= size.0 * size.1, "the whole screen at least");
        menus.current().draw_captions(size, &mut canvas);
        menus.list_frame(&[], ((0, 0), 0), size, &mut canvas);
        assert!(menus.campaign_frame(&[], size, &mut canvas), "the difficulty combo drew");
        let file = format!("game/compare/ui-screens/port-campaign-greeks-{name}.bmp");
        crate::hud::tests::save_bmp(&root().join(file), size, &pixels);
    }
    let size = (1024u32, 768u32);
    // The combo's row: 0.129 to 0.373 across, from 0.548 of 767 down, 20 pixels high. A left
    // click opens its list; a click on its third line chooses Hard and closes it.
    let (x, y) = (256, 420 + 10);
    let mut pixels = vec![0u32; (size.0 * size.1) as usize];
    let mut canvas = view::interface::Canvas::new(&mut pixels);
    let up = |x, y| Event::MouseUp { button: Button::Left, x, y };
    menus.campaign_frame(&[up(x, y)], size, &mut canvas);
    let position = crate::campaign_screen::DIFFICULTY_COMBO;
    let form = menus.form(super::CAMPAIGN_FORM).expect("the campaign form");
    assert!(form.combo_open(position), "the list opened");
    let (list, row) = form.combo_list_place(position, 3, size).expect("an open list");
    assert!(list.top >= 440.0 && list.bottom - list.top >= 3.0 * row, "three lines below");
    // The open list over the 16:9 frame, to compare with the original's capture.
    let wide = (1024u32, 576u32);
    let mut frame = vec![0u32; (wide.0 * wide.1) as usize];
    let mut wide_canvas = view::interface::Canvas::new(&mut frame);
    let under = menus.underlay();
    menus.current().draw_over(wide.0, wide.1, (false, under), &mut wide_canvas);
    menus.current().draw_captions(wide, &mut wide_canvas);
    menus.list_frame(&[], ((0, 0), 0), wide, &mut wide_canvas);
    menus.campaign_frame(&[], wide, &mut wide_canvas);
    let file = "game/compare/ui-screens/port-campaign-greeks-difficulty-open-1024x576.bmp";
    crate::hud::tests::save_bmp(&root().join(file), wide, &frame);
    #[allow(clippy::cast_possible_truncation, reason = "a pixel")]
    let third = (list.top + 2.0 + 2.5 * row) as i32;
    // The moving mouse alone moves the list's selection to the line under it, not the choice.
    let moved = |x, y| Event::MouseMoved { x, y };
    menus.campaign_frame(&[moved(x, third)], size, &mut canvas);
    let form = menus.form(super::CAMPAIGN_FORM).expect("the campaign form");
    assert_eq!(form.combo_line(), Some(2), "the line under the mouse");
    menus.campaign_frame(&[moved(x, 10)], size, &mut canvas);
    let form = menus.form(super::CAMPAIGN_FORM).expect("the campaign form");
    assert_eq!(form.combo_line(), Some(2), "kept off the list");
    assert!(form.combo_open(position), "still open");
    assert_ne!(menus.difficulty(), 2, "nothing chosen yet");
    menus.campaign_frame(&[up(x, third)], size, &mut canvas);
    assert_eq!(menus.difficulty(), 2, "Hard chosen");
    let form = menus.form(super::CAMPAIGN_FORM).expect("the campaign form");
    assert!(!form.combo_open(position), "the list closed");
}

/// The main menu's Game Tools leads to the game tools menu (form 9), whose Campaign Editor
/// opens the campaign editor's screen (form 24) on a new campaign: the editing controls' group
/// shows, the scenarios on offer are the install's folder's, a frame draws the three lists and the five
/// boxes, typing goes into the box with the keys, and Back with the name changed asks first
/// (0x1bfa); its No leaves for the main menu. Written to
/// `game/compare/ui-screens/port-campaign-editor-1024.bmp` (git-ignored).
#[test]
fn the_game_tools_open_the_campaign_editor() {
    use crate::campaign_editor_screen as screen;
    let Some(mut menus) = menus(3, "the_game_tools_open_the_campaign_editor") else {
        eprintln!("no game data; skipping");
        return;
    };
    if menus.form(screen::FORM).is_none() || menus.form(screen::TOOLS_FORM).is_none() {
        eprintln!("no campaign editor form; skipping");
        return;
    }
    assert_eq!(menus.press(screen::GAME_TOOLS), Outcome::Stay);
    assert_eq!(menus.showing, screen::TOOLS_FORM, "the game tools menu");
    assert_eq!(menus.press(screen::TOOLS_CAMPAIGN_EDITOR), Outcome::Stay);
    assert_eq!(menus.showing, screen::FORM, "the campaign editor");
    assert_eq!(menus.current().tab_shown(), Some(screen::UNLOCKED_GROUP), "editing controls");
    let editor = menus.campaign_editor.as_ref().expect("opened");
    assert!(editor.draft.new, "a new campaign");
    // The install's own scenarios folder, which may hold none.
    assert_eq!(editor.available.len(), editor.available_list.count() as usize, "a line each");
    let size = (1024u32, 768u32);
    let mut pixels = vec![0u32; (size.0 * size.1) as usize];
    let mut canvas = view::interface::Canvas::new(&mut pixels);
    menus.current().draw_over(size.0, size.1, (false, None), &mut canvas);
    menus.current().draw_captions(size, &mut canvas);
    menus.campaign_editor_frame((&[Event::Text('!')], (0, 0), 0), size, &mut canvas);
    let editor = menus.campaign_editor.as_ref().expect("opened");
    assert!(editor.unsaved(), "the name box took the key");
    crate::hud::tests::save_bmp(
        &root().join("game/compare/ui-screens/port-campaign-editor-1024.bmp"),
        size,
        &pixels,
    );
    assert_eq!(menus.press(screen::BACK), Outcome::Stay);
    assert_eq!(menus.showing, screen::FORM, "asked first");
    let asked = menus.messages.last().expect("a question");
    assert_eq!(asked.mode, crate::message_box::Mode::Question, "a question");
    let no = asked.answers[1];
    let crate::message_box::Then::Control(no) = no else { panic!("No goes on") };
    menus.messages.pop();
    assert_eq!(menus.press(no), Outcome::Stay);
    assert_eq!(menus.showing, crate::hud::MAIN_MENU_FORM, "left without saving");
}

/// The two old campaign forms the shipped game never opens (`notes/interface.md` 14): form 10,
/// "Choose Campaign Screen" (a title, a label, a file list and Begin and Cancel buttons) and
/// form 14, "Campaign Screen" (a name label and Start New Game, Load Saved Game and Back
/// buttons). No event of `dbuicontrolevents` or `dbuiformevents` names a control or the form,
/// and no code asks the interface manager for them, so they only draw. Each is drawn headless at
/// 1024 × 768 over a grey screen to `game/compare/ui-screens/port-form-<form>-1024.bmp`
/// (git-ignored), and writes pixels and its captions.
#[test]
fn the_old_campaign_forms_draw() {
    let root = root();
    if !root.join("game/data/db/dbuiforms.dat").exists() {
        eprintln!("no game data; skipping");
        return;
    }
    let directory = root.join("game/compare/ui-screens");
    std::fs::create_dir_all(&directory).unwrap();
    let (width, height) = (1024u32, 768u32);
    for form in [super::CHOOSE_CAMPAIGN_FORM, super::OLD_CAMPAIGN_FORM] {
        let hud = crate::hud::Hud::load(&root, form).unwrap();
        let mut pixels = vec![0x0040_4040u32; (width * height) as usize];
        let mut canvas = view::interface::Canvas::new(&mut pixels);
        let written = hud.draw(width, height, false, &mut canvas);
        let captions = hud.draw_captions((width, height), &mut canvas);
        assert!(written > 0, "form {form}: pixels written");
        assert!(captions > 0, "form {form}: its captions");
        crate::hud::tests::save_bmp(
            &directory.join(format!("port-form-{form}-{width}.bmp")),
            (width, height),
            &pixels,
        );
    }
}

/// The WON.net stat screen (form 21): its service is gone, so the port only draws it
/// (`notes/interface.md` 18). Drawn headless at 1024 x 768 over a grey screen to
/// `game/compare/ui-screens/port-form-21-1024.bmp` (git-ignored), with its pixels and captions.
#[test]
fn the_stat_screen_draws() {
    let root = root();
    if !root.join("game/data/db/dbuiforms.dat").exists() {
        eprintln!("no game data; skipping");
        return;
    }
    let directory = root.join("game/compare/ui-screens");
    std::fs::create_dir_all(&directory).unwrap();
    let (width, height) = (1024u32, 768u32);
    let hud = crate::hud::Hud::load(&root, 21).unwrap();
    let mut pixels = vec![0x0040_4040u32; (width * height) as usize];
    let mut canvas = view::interface::Canvas::new(&mut pixels);
    let written = hud.draw(width, height, false, &mut canvas);
    let captions = hud.draw_captions((width, height), &mut canvas);
    assert!(written > 0, "pixels written");
    assert!(captions < 64, "its captions, if any");
    crate::hud::tests::save_bmp(&directory.join("port-form-21-1024.bmp"), (width, height), &pixels);
}

/// The saved game screen (form 13, `notes/interface.md` 18): Delete asks string 0x271d first and
/// removes the selected game only on Yes, a double press on a line is Load (event 42), and the
/// form draws its title, list and buttons at 1024 × 768 to
/// `game/compare/ui-screens/port-form-13-1024.bmp` (git-ignored). The game is a file of the
/// test's own under the system's temporary folder, never one of the user's.
#[test]
fn the_saved_game_screen_deletes_and_loads() {
    let Some(mut menus) = menus(1, "the_saved_game_screen_deletes_and_loads") else {
        eprintln!("no game data; skipping");
        return;
    };
    menus.press(super::SINGLE_PLAYER);
    menus.press(super::LOAD_SAVED_GAME);
    assert_eq!(menus.showing, super::SAVED_FORM);
    let game = std::env::temp_dir().join(format!("ee-saved-{}.ees", std::process::id()));
    std::fs::write(&game, b"a game").unwrap();
    menus.scenarios = vec![game.clone()];
    menus.list = view::controls::ListBox::new(1, 5);
    assert_eq!(menus.press(super::SAVED_DELETE), Outcome::Stay, "nothing selected");
    assert!(menus.messages.is_empty(), "no question without a game");
    assert!(menus.list.select(0));
    menus.press(super::SAVED_DELETE);
    assert_eq!(menus.messages.len(), 1, "the question");
    assert!(menus.messages[0].text.len() > 4, "string 0x271d: {}", menus.messages[0].text);
    assert!(game.exists(), "asked, not yet deleted");
    // The box's No closes it and keeps the game.
    menus.messages.pop();
    assert!(game.exists());
    // Load by a double press: two presses on the line within 250 ms, then Load's control.
    let size = (800, 600);
    let form = menus.form(super::SAVED_FORM).unwrap();
    let (place, row) = form.list_place(size).unwrap();
    #[allow(clippy::cast_possible_truncation, reason = "on screen")]
    let over = (((place.left + place.right) * 0.5) as i32, (place.top + row * 0.5) as i32);
    let press = [Event::MouseDown { button: Button::Left, x: over.0, y: over.1 }];
    let mut pixels = vec![0u32; 800 * 600];
    let mut canvas = view::interface::Canvas::new(&mut pixels);
    menus.list_frame(&press, (over, 1000), size, &mut canvas);
    assert_eq!(menus.take_double_click(), None, "one press");
    menus.list_frame(&press, (over, 1100), size, &mut canvas);
    assert_eq!(menus.take_double_click(), Some(super::SAVED_LOAD), "the second within 250 ms");
    assert_eq!(menus.take_double_click(), None, "taken once");
    menus.list_frame(&press, (over, 1500), size, &mut canvas);
    menus.list_frame(&press, (over, 1900), size, &mut canvas);
    assert_eq!(menus.take_double_click(), None, "too slow");
    // Yes removes the file.
    assert_eq!(menus.press(super::SAVED_DELETE_CONFIRMED), Outcome::Stay);
    assert!(!game.exists(), "the game was deleted");
    assert_eq!(menus.showing, super::SAVED_FORM, "the screen stays");
    // The form draws.
    let directory = root().join("game/compare/ui-screens");
    std::fs::create_dir_all(&directory).unwrap();
    let (width, height) = (1024u32, 768u32);
    let mut pixels = vec![0x0040_4040u32; (width * height) as usize];
    let mut canvas = view::interface::Canvas::new(&mut pixels);
    let hud = menus.current();
    let written = hud.draw(width, height, false, &mut canvas);
    let captions = hud.draw_captions((width, height), &mut canvas);
    assert!(written > 0 && captions > 0, "pixels and captions");
    crate::hud::tests::save_bmp(&directory.join("port-form-13-1024.bmp"), (width, height), &pixels);
}

/// The learning campaign (the single-player menu's button 362, event 93) opens the campaign
/// screen with the list-all flag, so every scenario is listed, and Back returns to the
/// single-player menu; the play campaign form's Play Saved Game (403, event 90) opens the saved
/// game screen and its Cancel returns to that form (`notes/interface.md` 18).
#[test]
fn the_learning_campaign_and_the_play_campaign_saved_games_open() {
    let Some(mut menus) = menus(1, "the_learning_campaign_and_the_saved_games") else {
        eprintln!("no game data; skipping");
        return;
    };
    menus.press(super::SINGLE_PLAYER);
    menus.press(super::PLAY_CAMPAIGN);
    assert_eq!(menus.press(super::PLAY_SAVED_GAME), Outcome::Stay);
    assert_eq!(menus.showing, super::SAVED_FORM, "the saved game screen");
    assert_eq!(menus.press(super::SAVED_CANCEL), Outcome::Stay);
    assert_eq!(menus.showing, super::PLAY_CAMPAIGN_FORM, "back to the play campaign form");
    menus.press(super::BACK_TO_SINGLE_PLAYER);
    menus.press(super::LOAD_SAVED_GAME);
    menus.press(super::SAVED_CANCEL);
    assert_eq!(menus.showing, super::SINGLE_PLAYER_FORM, "back to the single-player menu");
    let archive = root().join(crate::campaigns::FOLDER).join("EELearningCampaign.ssa");
    if !archive.exists() || menus.form(super::CAMPAIGN_FORM).is_none() {
        eprintln!("no learning campaign; skipping");
        return;
    }
    assert_eq!(menus.press(super::LEARNING_CAMPAIGN), Outcome::Stay);
    assert_eq!(menus.showing, super::CAMPAIGN_FORM, "the campaign screen");
    let campaign = menus.campaign.as_ref().expect("the campaign loaded");
    assert_eq!(campaign.name, "EELearningCampaign");
    assert_eq!(
        menus.campaign_lines.len(),
        campaign.scenarios.len(),
        "every scenario listed, whatever the progress"
    );
    assert_eq!(menus.press(super::CAMPAIGN_BACK), Outcome::Stay);
    assert_eq!(menus.showing, super::SINGLE_PLAYER_FORM, "Back to the single-player menu");
}

/// The scenario screen's Load keeps the started scenario's name in the options, and the screen's
/// next opening selects it (`EEUIESCLLoadScreen::ProcessEvent` 005d7bce, `crate::load_screens`);
/// the saved game screen's Load refuses a damaged game with string 0x1bf1 and starts nothing.
#[test]
fn the_file_screens_remember_and_refuse() {
    let Some(mut menus) = menus(1, "the_file_screens_remember_and_refuse") else {
        eprintln!("no game data; skipping");
        return;
    };
    menus.press(super::SINGLE_PLAYER);
    menus.press(super::PLAY_SCENARIO);
    if menus.scenarios.len() < 2 {
        eprintln!("fewer than two scenarios; skipping");
        return;
    }
    assert!(menus.list.selected().is_none(), "nothing remembered yet");
    let last = u32::try_from(menus.scenarios.len() - 1).unwrap();
    // The name is what is remembered: a folder of loose scenarios, listed where the usual folders
    // are missing, may hold it twice, and the first of the name is selected.
    let names: Vec<String> = menus.scenarios.iter().map(|p| crate::load_screens::name(p)).collect();
    let first = names.iter().position(|name| *name == names[last as usize]).unwrap();
    let first = u32::try_from(first).unwrap();
    assert!(menus.list.select(last));
    let chosen = menus.scenarios[last as usize].clone();
    assert_eq!(menus.press(super::LOAD_SCENARIO), Outcome::Start(chosen));
    menus.press(super::CANCEL_SCENARIO);
    menus.press(super::PLAY_SCENARIO);
    assert_eq!(menus.list.selected(), Some(first), "the remembered scenario selected");
    let shown = menus.list.top()..menus.list.top() + menus.list.page();
    assert!(shown.contains(&first), "and shown");
    menus.press(super::CANCEL_SCENARIO);
    menus.press(super::LOAD_SAVED_GAME);
    let game = std::env::temp_dir().join(format!("ee-damaged-{}.ees", std::process::id()));
    std::fs::write(&game, b"not a saved game").unwrap();
    menus.scenarios = vec![game.clone()];
    menus.list = view::controls::ListBox::new(1, 5);
    assert!(menus.list.select(0));
    assert_eq!(menus.press(super::SAVED_LOAD), Outcome::Stay, "refused");
    assert_eq!(menus.messages.len(), 1, "the damaged file's notice");
    let _ = std::fs::remove_file(&game);
}

/// Pressing the main menu's Single Player button makes its click sound: the left button going
/// down on it queues `button3.wav` (`UIButton::ButtonDown`), and the menus' speaker, which has
/// that file in its bank, starts it; letting go makes no second click. The speaker is muted, as
/// every test's is, so nothing sounds.
#[test]
fn a_main_menu_button_clicks_as_it_goes_down() {
    let Some(mut menus) = menus(1, "a_main_menu_button_clicks_as_it_goes_down") else {
        eprintln!("no game data; skipping");
        return;
    };
    menus.music = Some(crate::menu_music::MenuMusic::load(&root(), true));
    let Some(point) = centre_of(super::SINGLE_PLAYER) else { return };
    let size = (800, 600);
    let down = [Event::MouseDown { button: Button::Left, x: point.0, y: point.1 }];
    menus.current().track_press(&down, size);
    assert_eq!(menus.play_presses(), 1, "the press went down with its click");
    let up = [Event::MouseUp { button: Button::Left, x: point.0, y: point.1 }];
    menus.current().track_press(&up, size);
    assert_eq!(menus.play_presses(), 0, "letting go is silent");
    assert_eq!(menus.press(super::SINGLE_PLAYER), Outcome::Stay, "the press still acts");
}

/// The main menu's Multiplayer opens the WON lobby's LAN screen, as the original's handler
/// always queues the lobby (`EEUIEMSEMultiPlayer::ProcessEvent` 005d1653, `FUN_0067f2a5(0)`
/// is 1), taking the options' Player Name; the main menu stays the form showing, for Logout
/// to return to. The lobby takes free ports, never the original's. Skipped without the user's
/// lobby scripts. The screen is written to `ui-screens/port-multiplayer-entry.bmp`.
#[test]
fn multiplayer_opens_the_won_lobby() {
    let Some(mut menus) = menus(5, "multiplayer_opens_the_won_lobby") else {
        eprintln!("no game data; skipping");
        return;
    };
    if crate::won::resource_folder(&root()).is_none() {
        eprintln!("no WONLobby Resources; skipping");
        return;
    }
    std::fs::write(&menus.options, "reg.Player Name=Tyler\n").unwrap();
    menus.lan_ports = lan::Ports::free().unwrap();
    assert_eq!(menus.showing, crate::hud::MAIN_MENU_FORM);
    assert_eq!(menus.press(super::MULTIPLAYER), Outcome::Stay);
    assert_eq!(menus.showing, crate::hud::MAIN_MENU_FORM, "form 30 is not shown");
    let lan = menus.lan.as_mut().expect("the lobby's screen opened");
    lan.frame(&[], (3840, 2160));
    let (pixels, (width, height)) = lan.pixels();
    let mut rgb: Vec<[u8; 3]> =
        pixels.iter().map(|p| p.to_be_bytes()).map(|[_, r, g, b]| [r, g, b]).collect();
    let (width, height) = (width.unsigned_abs(), height.unsigned_abs());
    let image = view::Image { width, height, pixels: &mut rgb };
    let mut out = vec![0u8; view::bmp_bytes(width, height) as usize];
    view::write_bmp(&image, &mut out);
    let folder = root().join("game/compare/ui-screens");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("port-multiplayer-entry.bmp"), out).unwrap();
}

/// Removes a test's own player profile from the install when the test ends, however it ends.
struct Profile(std::path::PathBuf);

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The menus as a game sends the person back to them (`crate::game_flow`): a new run with
/// `--menus WHERE`, read back as the run reads it, on a test profile's progress.
fn menus_back_on(arguments: &[String], player: &str, test: &str) -> Menus {
    assert_eq!(arguments[0], "--menus", "the menus' flag");
    let screen = crate::game_flow::decode(&arguments[1]).expect("a screen the run reads");
    let mut menus = menus(2, test).expect("the menus loaded before");
    menus.player = player.to_string();
    menus.open_at(&screen);
    menus
}

/// A campaign played through as a person plays it (`notes/private/campaigns.md` 6): the campaign's
/// button
/// opens the campaign screen on the first scenario; Start Game starts it with its briefing;
/// the game is won and its progress kept (`EEPhysics::EndGame_00545d2a`); the summary's Exit
/// (`EEUIEPGSEExit::ProcessEvent` 005d3143) goes back to the campaign screen, which lists the
/// won scenario marked and selects the next; Start Game starts that one, which carries the
/// civilization the first ended with; a second win selects the third. A defeat goes back with
/// the same scenario selected, and Back returns to the play campaign form. The progress is a
/// test profile's, removed at the end.
#[test]
fn a_campaign_plays_on_from_scenario_to_scenario() {
    use crate::game_flow::{Menu, Source};
    let test = "a_campaign_plays_on_from_scenario_to_scenario";
    let Some(mut menus) = menus(2, test) else {
        eprintln!("no game data; skipping");
        return;
    };
    let (button, name) = crate::campaigns::BUTTONS[1];
    let archive = root().join(crate::campaigns::FOLDER).join(format!("{name}.ssa"));
    if !archive.exists() || menus.form(super::CAMPAIGN_FORM).is_none() {
        eprintln!("no campaigns; skipping");
        return;
    }
    let player = format!("ee-test-flow-{}", std::process::id());
    let profile = root().join(crate::campaign_progress::USERS).join(&player);
    let _removed = Profile(profile.clone());
    menus.player.clone_from(&player);
    menus.press(super::SINGLE_PLAYER);
    menus.press(super::PLAY_CAMPAIGN);
    assert_eq!(menus.press(button), Outcome::Stay);
    assert_eq!(menus.showing, super::CAMPAIGN_FORM, "the campaign screen");
    assert_eq!(menus.campaign_list.selected(), Some(0), "the first scenario, nothing won");
    for step in 0..2_usize {
        let Outcome::Start(path) = menus.press(super::START_CAMPAIGN_SCENARIO) else {
            panic!("Start Game starts the selected scenario");
        };
        let scenarios = menus.campaign.as_ref().expect("the campaign").scenarios.clone();
        assert!(path.ends_with(&scenarios[step]), "scenario {step}: {}", path.display());
        let run = crate::game_flow::scenario_arguments(path.as_os_str(), (true, 1));
        assert_eq!(run[2], "--briefing", "the game opens on its briefing");
        // The game's run: a campaign game, which carries what the scenario before it ended
        // with, and keeps its win.
        let civilizations = [(1, crate::campaign_progress::civilization_file(b"Test", &[]))];
        let mut game = crate::campaign_progress::Game::for_scenario(
            &root(),
            path.to_str(),
            civilizations.into_iter().collect(),
        )
        .expect("a campaign game");
        game.player.clone_from(&player);
        assert_eq!(game.carried().is_some(), step > 0, "the scenario before carries over");
        game.won(1, 10).expect("the progress kept");
        let screen = crate::game_flow::after_summary(Some(&game.campaign), Source::Campaign);
        assert_eq!(screen, Menu::Campaign(name.to_string()), "Exit reopens the campaign screen");
        menus = menus_back_on(&crate::game_flow::menus_arguments(&screen), &player, test);
        assert_eq!(menus.showing, super::CAMPAIGN_FORM, "back on the campaign screen");
        let next = u32::try_from(step + 1).unwrap();
        assert_eq!(menus.campaign_list.selected(), Some(next), "the next scenario selected");
        assert_eq!(menus.campaign_completed, next, "the wins kept");
        assert!(menus.campaign_lines[..=step].iter().all(|(_, marked)| *marked), "marked");
        assert!(!menus.campaign_lines[step + 1].1, "the next unmarked");
    }
    // A defeat keeps nothing: Exit goes back with the same scenario selected.
    let Outcome::Start(third) = menus.press(super::START_CAMPAIGN_SCENARIO) else {
        panic!("the third starts");
    };
    let game =
        crate::campaign_progress::Game::for_scenario(&root(), third.to_str(), Default::default());
    let lost = game.expect("a campaign game");
    let screen = crate::game_flow::after_summary(Some(&lost.campaign), Source::Campaign);
    menus = menus_back_on(&crate::game_flow::menus_arguments(&screen), &player, test);
    assert_eq!(menus.campaign_list.selected(), Some(2), "the lost scenario again");
    assert_eq!(menus.press(super::CAMPAIGN_BACK), Outcome::Stay);
    assert_eq!(menus.showing, super::PLAY_CAMPAIGN_FORM, "Back to the play campaign form");
    assert!(profile.exists(), "the test's progress was written to its own profile");
}

/// The other screens a game goes back to open as the presses that lead there open them: the
/// scenario screen, the saved game screen, the setup screen, the play campaign form, and the
/// learning campaign's screen, whose Back returns to the single-player menu.
#[test]
fn the_menus_open_where_a_game_goes_back() {
    use crate::game_flow::Menu;
    let test = "the_menus_open_where_a_game_goes_back";
    if menus(3, test).is_none() {
        eprintln!("no game data; skipping");
        return;
    }
    let player = crate::campaign_progress::PLAYER;
    let at =
        |screen: Menu| menus_back_on(&crate::game_flow::menus_arguments(&screen), player, test);
    assert_eq!(at(Menu::Main).showing, crate::hud::MAIN_MENU_FORM);
    assert_eq!(at(Menu::Scenarios).showing, super::SCENARIO_FORM);
    assert_eq!(at(Menu::SavedGames).showing, super::SAVED_FORM);
    assert_eq!(at(Menu::PlayCampaign).showing, super::PLAY_CAMPAIGN_FORM);
    let setup = at(Menu::Setup);
    assert!(setup.lobby.is_none() || setup.showing == super::SETUP_FORM, "the setup screen");
    let archive = root().join(crate::campaigns::FOLDER).join("EELearningCampaign.ssa");
    if !archive.exists() {
        eprintln!("no learning campaign; skipping the rest");
        return;
    }
    let mut learning = at(Menu::Campaign("EELearningCampaign".into()));
    assert_eq!(learning.showing, super::CAMPAIGN_FORM, "the learning campaign's screen");
    let listed = learning.campaign.as_ref().map_or(0, |c| c.scenarios.len());
    assert_eq!(learning.campaign_lines.len(), listed, "every scenario listed");
    learning.press(super::CAMPAIGN_BACK);
    assert_eq!(learning.showing, super::SINGLE_PLAYER_FORM, "Back to the single-player menu");
}

/// A LAN game goes back to the LAN screen, as the main menu's Multiplayer opens it: its players
/// can host or join another without starting the program again.
#[test]
fn the_menus_open_on_the_lan_screen_after_a_lan_game() {
    use crate::game_flow::{Menu, Source, after_summary, popped};
    let Some(mut menus) = menus(3, "the_menus_open_on_the_lan_screen_after_a_lan_game") else {
        eprintln!("no game data; skipping");
        return;
    };
    assert_eq!(popped(Source::Lan), Menu::Lan, "with no summary to show");
    let mut arguments = crate::game_flow::menus_arguments(&after_summary(None, Source::Lan));
    arguments.extend(["--played-as".to_owned(), "Unknown1500".to_owned()]);
    let options = crate::parse(&arguments).unwrap();
    menus.lan_ports = lan::Ports::free().unwrap();
    menus.showing = crate::hud::MAIN_MENU_FORM;
    menus.played_as.clone_from(&options.played_as);
    assert_eq!(menus.played_as.as_deref(), Some("Unknown1500"), "the name of the game left");
    menus.open_at(options.menus.as_ref().expect("a screen"));
    let lobby = crate::won::resource_folder(&root()).is_some();
    assert_eq!(menus.lan.is_some(), lobby, "the LAN screen shows");
    assert_eq!(menus.messages.is_empty(), lobby, "or why it does not");
}

/// The menus show their controls' help strings as the original's forms do (`crate::tool_tips`):
/// on the main menu after the form's two seconds, under the mouse on the help label's tan, and
/// gone under a message box; every form with a help label has strings to show in it. The main
/// menu's is saved to `game/compare/ui-screens/port-tip-main-menu.bmp`.
#[test]
fn the_menus_show_tool_tips() {
    let Some(mut menus) = menus(3, "the_menus_show_tool_tips") else {
        eprintln!("no game data; skipping");
        return;
    };
    let size = (1024u32, 768u32);
    menus.showing = crate::hud::MAIN_MENU_FORM;
    assert_eq!(menus.current().help_delay(), 2000, "the form's own delay");
    let mut pixels = vec![0u32; (size.0 * size.1) as usize];
    let mut canvas = view::interface::Canvas::new(&mut pixels);
    menus.current().draw(size.0, size.1, false, &mut canvas);
    // The first button is half way across the frame, at about a third of its height.
    let mouse = (512, 264);
    let index = menus.current().tooltip_at(mouse, size).expect("a button's help");
    let text = menus.current().help_string(index).map(str::to_owned);
    assert_eq!(text.as_deref(), Some("Go to the Single Player Menu"));
    assert_eq!(menus.draw_tip((mouse, 5000), size, &mut canvas), 0, "the wait begins");
    assert_eq!(menus.draw_tip((mouse, 6999), size, &mut canvas), 0, "not yet");
    assert!(menus.draw_tip((mouse, 7000), size, &mut canvas) > 0, "two seconds later");
    let below = ((264 + 32) * size.0 + 513) as usize;
    assert_eq!(pixels[below], 0x00e9_dabb, "the label's background, 32 under the mouse");
    let path = root().join("game/compare/ui-screens/port-tip-main-menu.bmp");
    crate::hud::tests::save_bmp(&path, size, &pixels);
    for form in [super::SETTINGS_FORM, super::SINGLE_PLAYER_FORM] {
        menus.showing = form;
        assert!(menus.current().help_string(0).is_some(), "form {form}: strings");
        assert!(menus.current().help_delay() >= 1000, "form {form}: its delay");
    }
}
