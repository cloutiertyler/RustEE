//! Tests of the Game Tools menu, the Civilization Builder, and the two choosers over the user's
//! data, skipped without it. They run on a root of their own (the user's `game/` linked in,
//! its `Users` and `Campaigns` folders their own) so nothing is written to the user's files.

use super::{CIVILIZATION_BUILDER, TOOLS_FORM};
use super::{DELETE_CONFIRMED, OVERWRITE_CONFIRMED};
use crate::campaign_editor_screen::{GAME_TOOLS, TOOLS_RETURN};
use crate::civ_builder as civ;
use crate::menus::{CAMPAIGN_BACK, CAMPAIGN_FORM, CUSTOM_FORM, Menus, PLAY_CAMPAIGN_FORM};
use platform::{Button, Event};
use std::path::{Path, PathBuf};
use view::interface::Canvas;

fn real_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[cfg(unix)]
fn link(from: &Path, to: &Path) {
    std::os::unix::fs::symlink(from.canonicalize().unwrap(), to).unwrap();
}

/// Windows makes symbolic links only with a privilege a test cannot count on, so the tests
/// that need a linked root skip there (`temp_root`).
#[cfg(not(unix))]
fn link(_: &Path, _: &Path) {
    unreachable!("temp_root returns no root without symbolic links");
}

/// Links every entry of `from` into the new folder `to` except those `skip` names, and returns
/// `to`.
fn mirror(from: &Path, to: &Path, skip: &[&str]) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let name = entry.file_name();
        if !skip.iter().any(|s| name.to_str() == Some(*s)) {
            link(&entry.path(), &to.join(name));
        }
    }
}

/// A root of the test's own: the user's `game/` entries linked in, the install's `Users` empty
/// and its `Campaigns` holding links to the shipped campaigns and, when `custom`, one of the
/// player's own (a link to the Greeks' archive named "My Campaign").
fn temp_root(test: &str, custom: bool) -> Option<PathBuf> {
    let real = real_root();
    let install = real.join("game/installed/Empire Earth");
    if !real.join("game/data/db/dbuiforms.dat").exists() || !install.join("Data/Campaigns").exists()
    {
        return None;
    }
    if cfg!(not(unix)) {
        eprintln!("no symbolic links; skipping");
        return None;
    }
    let root = std::env::temp_dir().join(format!("ee-tools-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let game = root.join("game");
    mirror(&real.join("game"), &game, &["installed"]);
    // The language DLL is found by a walk that does not follow links, so it is copied in.
    if let Some(dll) = crate::hud::language(&real) {
        std::fs::write(game.join("Language.dll"), dll).unwrap();
    }
    let installed = game.join("installed/Empire Earth");
    mirror(&real.join("game/installed"), &game.join("installed"), &["Empire Earth"]);
    mirror(&install, &installed, &["Data", "Users"]);
    std::fs::create_dir_all(installed.join("Users")).unwrap();
    let data = installed.join("Data");
    mirror(&install.join("Data"), &data, &["Campaigns"]);
    mirror(&install.join("Data/Campaigns"), &data.join("Campaigns"), &[]);
    if custom {
        link(
            &install.join("Data/Campaigns/EETheGreeks.ssa"),
            &data.join("Campaigns/My Campaign.ssa"),
        );
    }
    Some(root)
}

fn menus(test: &str, custom: bool) -> Option<(Menus, PathBuf)> {
    let root = temp_root(test, custom)?;
    let options = root.join("options.txt");
    let menus = Menus::load_with(&root, 4, &options)?;
    Some((menus, root))
}

fn up(x: i32, y: i32) -> Event {
    Event::MouseUp { button: Button::Left, x, y }
}

/// A click's press and release.
fn click(x: i32, y: i32) -> [Event; 2] {
    [Event::MouseDown { button: Button::Left, x, y }, up(x, y)]
}

/// A frame of the form showing, as the menus' loop draws it, into a new picture.
fn picture(menus: &mut Menus, events: &[Event], now: u64) -> (Vec<u32>, (u32, u32)) {
    let size = crate::display::frame();
    let mut pixels = vec![0u32; (size.0 * size.1) as usize];
    let mut canvas = Canvas::new(&mut pixels);
    menus.draw_below(size, &mut canvas);
    let under = menus.underlay();
    menus.current().draw_over(size.0, size.1, (false, under), &mut canvas);
    let titles = menus.caption_titles();
    let titles: Vec<(u32, &str)> = titles.iter().map(|(c, t)| (*c, t.as_str())).collect();
    menus.current().draw_captions_with(size, &mut canvas, &titles);
    menus.tools_frame(events, ((0, 0), now), size, &mut canvas);
    menus.list_frame(events, ((0, 0), now), size, &mut canvas);
    menus.draw_message(size, &mut canvas);
    (pixels, size)
}

fn save(name: &str, shot: &(Vec<u32>, (u32, u32))) {
    let directory = real_root().join("game/compare/ui-screens");
    std::fs::create_dir_all(&directory).unwrap();
    crate::hud::tests::save_bmp(&directory.join(name), shot.1, &shot.0);
}

/// The middle of line `line` of the list at `position`, on the builder form.
fn line_point(menus: &Menus, form: i32, position: u32, line: u32) -> (i32, i32) {
    let size = crate::display::frame();
    let (place, row) = menus.form(form).unwrap().list_rect_of(position, size).unwrap();
    #[allow(clippy::cast_possible_truncation, reason = "a pixel")]
    let point = (place.left as i32 + 40, (place.top + row * (line as f32 + 0.5)) as i32);
    point
}

/// The middle of the first button of the top message box.
fn box_button(menus: &Menus) -> (i32, i32) {
    let layout = menus.messages.last().unwrap().layout(crate::display::frame(), 0);
    let place = layout.buttons[0].as_ref().unwrap();
    #[allow(clippy::cast_possible_truncation, reason = "a pixel")]
    let point =
        (((place.left + place.right) / 2.0) as i32, ((place.top + place.bottom) / 2.0) as i32);
    point
}

/// The Game Tools button of the main menu opens the Game Tools form, whose Civilization Builder
/// button opens the builder on a new civilization (the points left and Accept Changes hidden),
/// and whose Return goes back to the main menu; the Scenario Editor button asks for the editor on
/// a new blank map, and the Campaign Editor opens its own screen (`menus::tests`).
#[test]
fn game_tools_lead_to_the_builder() {
    let Some((mut menus, root)) = menus("tools", false) else {
        eprintln!("no game data; skipping");
        return;
    };
    assert_eq!(menus.press(GAME_TOOLS), crate::menus::Outcome::Stay);
    assert_eq!(menus.showing, TOOLS_FORM);
    let crate::menus::Outcome::Edit(map) = menus.press(SCENARIO_EDITOR_BUTTON) else {
        panic!("the scenario editor opens");
    };
    assert!(map.starts_with(&root) && map.ends_with("game/editor/new-map.scn"), "a blank map");
    assert!(map.exists(), "written for the editor to open");
    assert_eq!(menus.showing, TOOLS_FORM, "the menus stay until the editor starts");
    menus.press(CIVILIZATION_BUILDER);
    assert_eq!(menus.showing, civ::BUILDER_FORM);
    let session = menus.tools.session.as_ref().expect("a session");
    assert!(session.builder.bought().is_empty() && session.builder.spent() == 0);
    assert!(session.available.count() > 20, "the bonuses are listed");
    assert_eq!(session.bought.count(), 0);
    let form = menus.form(civ::BUILDER_FORM).unwrap();
    assert!(form.list_rect_of(civ::AVAILABLE_LIST, crate::display::frame()).is_some());
    assert!(form.list_rect_of(civ::BOUGHT_LIST, crate::display::frame()).is_some());
    menus.press(civ::EXIT_BUTTON);
    assert_eq!(menus.showing, TOOLS_FORM, "Exit returns to the tools");
    menus.press(TOOLS_RETURN);
    assert_eq!(menus.showing, crate::hud::MAIN_MENU_FORM);
    let _ = std::fs::remove_dir_all(&root);
}

/// The Game Tools menu's Scenario Editor button.
const SCENARIO_EDITOR_BUTTON: u32 = 232;

/// One click on an available bonus buys it (the list's button-up event, 1008, is "CB Upgrade
/// purchased"; the points spent show what it cost) and moves it to the bought list; a click on a
/// heading selects the bonus below it, which is bought; one click on a bought bonus returns it
/// ("CB Upgrade returned"); Return on the lists does nothing; and what was spent follows each step.
#[test]
fn bonuses_move_between_the_lists() {
    let Some((mut menus, root)) = menus("moves", false) else {
        eprintln!("no game data; skipping");
        return;
    };
    menus.press(GAME_TOOLS);
    menus.press(CIVILIZATION_BUILDER);
    let at = line_point(&menus, civ::BUILDER_FORM, civ::AVAILABLE_LIST, 1);
    let [press, release] = click(at.0, at.1);
    picture(&mut menus, &[press], 0);
    let session = menus.tools.session.as_ref().unwrap();
    assert!(session.builder.bought().is_empty(), "the press only selects");
    assert_eq!(session.available.selected(), Some(1), "the line pressed");
    picture(&mut menus, &[release], 0);
    let session = menus.tools.session.as_ref().unwrap();
    assert_eq!(session.builder.bought().len(), 1, "one click buys it");
    let first = session.builder.bought()[0];
    assert!(session.builder.spent() > 0, "and spends points");
    assert_eq!(session.bought.count(), 2, "a heading and the bonus");
    // A heading's click moves the selection to the bonus below, which is bought.
    let at = line_point(&menus, civ::BUILDER_FORM, civ::AVAILABLE_LIST, 0);
    picture(&mut menus, &click(at.0, at.1), 5000);
    let session = menus.tools.session.as_ref().unwrap();
    assert_eq!(session.builder.bought().len(), 2, "a heading's click buys the bonus below");
    // Return does nothing on the lists.
    picture(&mut menus, &[Event::KeyDown(platform::KEY_RETURN)], 7000);
    let session = menus.tools.session.as_ref().unwrap();
    assert_eq!(session.builder.bought().len(), 2, "Return buys nothing");
    let spent = session.builder.spent();
    // A click on a bought bonus returns it.
    let at = line_point(&menus, civ::BUILDER_FORM, civ::BOUGHT_LIST, 1);
    picture(&mut menus, &click(at.0, at.1), 9000);
    let session = menus.tools.session.as_ref().unwrap();
    assert_eq!(session.builder.bought().len(), 1, "a bonus returned");
    assert!(session.builder.spent() < spent, "its points back");
    assert!(first != 0, "a bonus code");
    let _ = std::fs::remove_dir_all(&root);
}

/// Saving a civilization that has no name asks its name first; the name goes to the saving form,
/// whose Save writes the file; a second save asks before writing over it; Delete asks too; a
/// premade civilization's name is refused; and Load brings back the name and the bonuses.
#[test]
fn the_dialogs_save_load_and_delete() {
    let Some((mut menus, root)) = menus("files", false) else {
        eprintln!("no game data; skipping");
        return;
    };
    menus.press(GAME_TOOLS);
    menus.press(CIVILIZATION_BUILDER);
    // Buy two bonuses by clicking them.
    for now in [0, 1000] {
        let at = line_point(&menus, civ::BUILDER_FORM, civ::AVAILABLE_LIST, 1);
        picture(&mut menus, &click(at.0, at.1), now + 1);
    }
    let bought = menus.tools.session.as_ref().unwrap().builder.bought().to_vec();
    assert!(!bought.is_empty(), "something bought");
    // Unnamed: Save asks the name first.
    menus.press(civ::SAVE_BUTTON);
    assert_eq!(menus.showing, civ::NAME_FORM, "the naming form");
    assert!(menus.below().is_some(), "over the builder");
    menus.tools.session.as_mut().unwrap().typing.clear();
    let typed: Vec<Event> = "Sea Folk".chars().map(Event::Text).collect();
    picture(&mut menus, &typed, 2000);
    assert_eq!(
        menus.tools.session.as_ref().unwrap().typing.text().iter().collect::<String>(),
        "Sea Folk"
    );
    // Return in the name box is the form's OK (event 119, trigger 1009).
    picture(&mut menus, &[Event::KeyDown(platform::KEY_RETURN)], 2100);
    assert_eq!(menus.showing, civ::SAVE_FORM, "then the saving form");
    assert_eq!(menus.tools.session.as_ref().unwrap().builder.name, "Sea Folk");
    assert_eq!(
        menus.tools.session.as_ref().unwrap().typing.text().iter().collect::<String>(),
        "Sea Folk"
    );
    // A premade civilization's name is refused with a message.
    let reserved: Vec<Event> = "Babylon".chars().map(Event::Text).collect();
    menus.tools.session.as_mut().unwrap().typing.clear();
    picture(&mut menus, &reserved, 3000);
    menus.press(civ::SAVE_OK);
    assert_eq!(menus.showing, civ::SAVE_FORM, "stays");
    assert_eq!(menus.messages.len(), 1, "a message");
    assert!(
        menus.messages[0].text.is_empty()
            || menus.messages[0].text.contains("Babylon")
            || !menus.messages[0].text.contains("%s")
    );
    menus.messages.clear();
    // A real name saves.
    menus.tools.session.as_mut().unwrap().typing.clear();
    let name: Vec<Event> = "sea".chars().map(Event::Text).collect();
    picture(&mut menus, &name, 4000);
    menus.press(civ::SAVE_OK);
    assert_eq!(menus.showing, civ::BUILDER_FORM, "saved, back on the builder");
    let folder = civ::folder(&root, crate::campaign_progress::PLAYER);
    assert_eq!(civ::names(&folder), vec!["sea".to_owned()]);
    // Saving again asks before writing over.
    menus.press(civ::SAVE_BUTTON);
    assert_eq!(menus.showing, civ::SAVE_FORM, "named already: straight to the saving form");
    assert_eq!(
        menus.tools.session.as_ref().unwrap().typing.text().iter().collect::<String>(),
        "sea",
        "the last file name"
    );
    menus.press(civ::SAVE_OK);
    assert_eq!(menus.messages.len(), 1, "the overwrite question");
    menus.messages.clear();
    menus.press(OVERWRITE_CONFIRMED);
    assert_eq!(menus.showing, civ::BUILDER_FORM);
    // Load into a fresh builder.
    menus.press(civ::EXIT_BUTTON);
    menus.press(CIVILIZATION_BUILDER);
    assert!(menus.tools.session.as_ref().unwrap().builder.bought().is_empty(), "a new one");
    menus.press(civ::LOAD_BUTTON);
    assert_eq!(menus.showing, civ::LOAD_FORM);
    assert_eq!(menus.tools.session.as_ref().unwrap().files, vec!["sea".to_owned()]);
    menus.press(civ::LOAD_OK);
    assert_eq!(menus.showing, civ::LOAD_FORM, "nothing selected, nothing loads");
    menus.tools.session.as_mut().unwrap().file_list.select(0);
    menus.press(civ::LOAD_OK);
    assert_eq!(menus.showing, civ::BUILDER_FORM);
    let session = menus.tools.session.as_ref().unwrap();
    assert_eq!(session.builder.name, "Sea Folk");
    assert_eq!(session.builder.bought(), bought.as_slice(), "the bonuses back, in order");
    // A double press on a listed file loads it (event 120, trigger 1004); a slow second click
    // only selects.
    menus.press(civ::EXIT_BUTTON);
    menus.press(CIVILIZATION_BUILDER);
    menus.press(civ::LOAD_BUTTON);
    assert_eq!(menus.showing, civ::LOAD_FORM);
    let (place, row) =
        menus.form(civ::LOAD_FORM).unwrap().list_place(crate::display::frame()).unwrap();
    #[allow(clippy::cast_possible_truncation, reason = "a pixel")]
    let at = (place.left as i32 + 40, (place.top + row * 0.5) as i32);
    picture(&mut menus, &click(at.0, at.1), 20_000);
    picture(&mut menus, &click(at.0, at.1), 20_600);
    assert_eq!(menus.showing, civ::LOAD_FORM, "two slow clicks only select");
    picture(&mut menus, &click(at.0, at.1), 20_700);
    assert_eq!(menus.showing, civ::BUILDER_FORM, "a double press loads");
    assert_eq!(menus.tools.session.as_ref().unwrap().builder.bought(), bought.as_slice());
    // Delete asks, and removes.
    menus.press(civ::LOAD_BUTTON);
    menus.tools.session.as_mut().unwrap().file_list.select(0);
    menus.press(civ::LOAD_DELETE);
    assert_eq!(menus.messages.len(), 1, "the delete question");
    menus.messages.clear();
    menus.press(DELETE_CONFIRMED);
    assert!(civ::names(&folder).is_empty(), "deleted");
    assert_eq!(menus.showing, civ::LOAD_FORM);
    menus.press(civ::LOAD_CANCEL);
    assert_eq!(menus.showing, civ::BUILDER_FORM);
    let _ = std::fs::remove_dir_all(&root);
}

/// The custom campaign button opens the chooser listing the player's own campaigns with the
/// first selected and described; OK opens the campaign screen, whose Back returns to the
/// chooser; Cancel returns to the play campaign form; with no custom campaign a notice shows and
/// its OK closes the form.
#[test]
fn the_custom_campaign_chooser_opens_a_campaign() {
    let Some((mut menus, root)) = menus("custom", true) else {
        eprintln!("no game data; skipping");
        return;
    };
    menus.showing = PLAY_CAMPAIGN_FORM;
    menus.press(crate::custom_campaign::BUTTON);
    assert_eq!(menus.showing, CUSTOM_FORM);
    let screen = menus.tools.custom.as_ref().unwrap();
    assert_eq!(screen.names, vec!["My Campaign".to_owned()]);
    assert_eq!(screen.selected(), Some("My Campaign"), "the first selected");
    assert!(screen.description.contains("Ancient Greece"), "described: {}", screen.description);
    assert!(menus.messages.is_empty());
    let shot = picture(&mut menus, &[], 0);
    save("port-custom-campaign.bmp", &shot);
    menus.press(crate::custom_campaign::OK);
    assert_eq!(menus.showing, CAMPAIGN_FORM, "the campaign screen");
    assert_eq!(menus.campaign.as_ref().unwrap().name, "My Campaign");
    menus.press(CAMPAIGN_BACK);
    assert_eq!(menus.showing, CUSTOM_FORM, "Back returns to the chooser");
    menus.press(crate::custom_campaign::CANCEL);
    assert_eq!(menus.showing, PLAY_CAMPAIGN_FORM);
    let _ = std::fs::remove_dir_all(&root);
    // No custom campaign: a notice, whose OK closes the form.
    let Some((mut menus, root)) = menus_none() else { return };
    menus.showing = PLAY_CAMPAIGN_FORM;
    menus.press(crate::custom_campaign::BUTTON);
    assert_eq!(menus.showing, CUSTOM_FORM);
    assert_eq!(menus.messages.len(), 1, "the notice");
    let shot = picture(&mut menus, &[], 0);
    save("port-custom-campaign-none.bmp", &shot);
    let at = box_button(&menus);
    assert!(menus.answer_message(&[up(at.0, at.1)], crate::display::frame()));
    assert!(menus.messages.is_empty(), "closed");
    assert_eq!(menus.showing, PLAY_CAMPAIGN_FORM, "and the form with it");
    let _ = std::fs::remove_dir_all(&root);
}

fn menus_none() -> Option<(Menus, PathBuf)> {
    menus("custom-none", false)
}

/// The predefined civilization chooser lists the premade civilizations under their eras and opens
/// with the first one selected and its bonuses listed, as the original's does (in its picture,
/// `notes/interface.md` 15); a click on another lists that one's; OK keeps the choice and returns
/// to the form it was opened over. OK with none chosen, which takes a list without one, says to
/// choose.
#[test]
fn the_predefined_chooser_picks_a_civilization() {
    let Some((mut menus, root)) = menus("predefined", false) else {
        eprintln!("no game data; skipping");
        return;
    };
    if !crate::predefined_civ::folder(&root).exists() {
        eprintln!("no civilizations; skipping");
        return;
    }
    menus.showing = crate::hud::MAIN_MENU_FORM;
    assert!(menus.open_predefined());
    assert_eq!(menus.showing, crate::predefined_civ::FORM);
    let screen = menus.tools.predefined.as_mut().unwrap();
    assert_eq!(screen.list.selected(), Some(1), "the first civilization, under its era");
    assert!(screen.stats.count() > 0, "its bonuses listed");
    let chosen = screen.chosen.take();
    assert!(chosen.is_some(), "chosen as it opens");
    menus.press(crate::predefined_civ::OK);
    assert_eq!(menus.messages.len(), 1, "choose first");
    menus.messages.clear();
    let at = line_point(&menus, crate::predefined_civ::FORM, crate::predefined_civ::LIST, 2);
    let shot = picture(&mut menus, &click(at.0, at.1), 0);
    assert_eq!(menus.tools.predefined.as_ref().unwrap().list.selected(), Some(2));
    assert!(menus.tools.predefined.as_ref().unwrap().stats.count() > 0, "bonuses listed");
    save("port-predefined-civ.bmp", &shot);
    menus.press(crate::predefined_civ::OK);
    assert_eq!(menus.showing, crate::hud::MAIN_MENU_FORM, "back where it was opened");
    assert!(menus.tools.predefined_choice.is_some(), "a civilization chosen");
    let _ = std::fs::remove_dir_all(&root);
}

/// Every form draws for comparison: the Game Tools menu, the builder empty and with bonuses
/// bought, its three dialogs, to `game/compare/ui-screens/port-*.bmp` (git-ignored).
#[test]
fn the_civilization_forms_draw_for_comparison() {
    let Some((mut menus, root)) = menus("draw", false) else {
        eprintln!("no game data; skipping");
        return;
    };
    menus.press(GAME_TOOLS);
    let shot = picture(&mut menus, &[], 0);
    assert!(shot.0.iter().any(|p| *p != 0), "pixels");
    save("port-game-tools.bmp", &shot);
    menus.press(CIVILIZATION_BUILDER);
    let form = menus.form(civ::BUILDER_FORM).unwrap();
    assert!(form.caption_text(199).is_some_and(|t| t == "Civilization Bonuses"), "the labels");
    assert!(form.caption_text(205).is_some_and(|t| t == "Total Points Spent"));
    let empty = picture(&mut menus, &[], 0);
    save("port-civ-builder.bmp", &empty);
    for (n, now) in [(1u32, 0u64), (3, 1000), (4, 2000)] {
        let at = line_point(&menus, civ::BUILDER_FORM, civ::AVAILABLE_LIST, n);
        picture(&mut menus, &click(at.0, at.1), now);
        picture(&mut menus, &click(at.0, at.1), now + 100);
    }
    let bought = picture(&mut menus, &[], 5000);
    assert_ne!(empty.0, bought.0, "the lists and the points changed");
    save("port-civ-builder-bought.bmp", &bought);
    menus.press(civ::SAVE_BUTTON);
    let naming = picture(&mut menus, &[], 6000);
    save("port-civ-name.bmp", &naming);
    menus.press(civ::NAME_OK);
    let text: Vec<Event> = "Sea Folk".chars().map(Event::Text).collect();
    menus.tools.session.as_mut().unwrap().builder.rename("Sea Folk");
    menus.showing = civ::SAVE_FORM;
    let saving = picture(&mut menus, &text, 7000);
    save("port-civ-save.bmp", &saving);
    menus.press(civ::SAVE_CANCEL);
    menus.press(civ::LOAD_BUTTON);
    let loading = picture(&mut menus, &[], 8000);
    save("port-civ-load.bmp", &loading);
    assert_ne!(saving.0, loading.0, "the dialogs differ");
    let _ = std::fs::remove_dir_all(&root);
}
