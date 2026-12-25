use super::*;
use crate::preferences::{CANCEL, OK, SOUND_SLIDER};

/// The test's own options file, never the user's `game/options.txt`.
fn options_file(test: &str) -> std::path::PathBuf {
    let name = format!("ee-settings-{}-{test}.txt", std::process::id());
    let path = std::env::temp_dir().join(name);
    let _ = std::fs::remove_file(&path);
    assert!(!path.exists(), "a fresh file");
    path
}

/// The Game Settings form from the user's data, or none without it.
fn settings_form() -> Option<crate::hud::Hud> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let form = crate::hud::Hud::load(&root, crate::menus::SETTINGS_FORM).ok();
    if form.is_none() {
        eprintln!("no game data; skipping");
    }
    form
}

/// Options with every one of this module's controls away from its default.
fn changed() -> Preferences {
    let mut set = Preferences::original();
    set.extra.set_flag(SHOW_BLOOD, false);
    set.extra.set_flag(AMBIENT, false);
    set.extra.set_flag(REVERB, false);
    set.extra.set_real(MAX_SOUNDS, 150.0 * 0.01);
    set.extra.set_number(AUTOSAVE_INTERVAL, 5 * 60_000);
    set.extra.set_number(AUTOSAVE_COUNT, 3);
    set.sound = 30;
    set.side_scroll = 600;
    set
}

/// Shown and read back, each option comes through the form unchanged; the controls show them
/// as the fillers do (Low for reverb off, the slider at the percentage's hundredths, the
/// interval in minutes, the numbers beside the autosave sliders on the interface tab only);
/// with the music off, Off is checked and the reverb kept as it was.
#[test]
fn the_form_shows_and_reads_every_option() {
    let Some(form) = settings_form() else { return };
    let set = changed();
    set.show(&form);
    let widgets = &form.widgets;
    assert_eq!(widgets.checked(MUSIC_LOW), Some(true), "reverb off is Low");
    assert_eq!(widgets.slider(MAX_SOUNDS_SLIDER), Some(150));
    assert_eq!(widgets.slider(AUTOSAVE_MINUTES_SLIDER), Some(5), "minutes");
    assert_eq!(widgets.slider(AUTOSAVES_SLIDER), Some(3));
    assert_eq!(widgets.checked(AMBIENT_CHECK), Some(false));
    assert_eq!(widgets.checked(SHOW_BLOOD_CHECK), Some(false));
    assert_eq!(Preferences::read(&form, &Preferences::original()), set, "read back");
    form.show_tab(Some(1));
    assert!(numbers(&form).is_empty(), "the numbers are the interface tab's");
    form.show_tab(Some(3));
    let shown = numbers(&form);
    assert_eq!(shown, [(AUTOSAVE_MINUTES_LABEL, "5".into()), (AUTOSAVES_LABEL, "3".into())]);
    let quiet = Preferences { music_on: false, ..set };
    quiet.show(&form);
    assert_eq!(form.widgets.checked(crate::preferences::MUSIC_OFF), Some(true));
    let read = Preferences::read(&form, &quiet);
    assert!(!read.music_on && !read.extra.flag(REVERB), "off, the reverb as kept");
    // High sets the reverb.
    form.widgets.set_checked(crate::preferences::MUSIC_HIGH, true);
    assert!(Preferences::read(&form, &quiet).extra.flag(REVERB), "High is reverb on");
}

/// The options file keeps the screen's options: what OK saves loads back the same, and the
/// MIP options follow Hi-Res Textures as OK sets them (both 1 with it off).
#[test]
fn the_options_save_and_load() {
    let file = options_file("save");
    let mut set = changed();
    set.graphics.checks[crate::graphics_quality::TEXTURES] = false;
    set.extra.set_number("MIP Levels to Drop", 1);
    set.extra.set_number("Terrain MIP Levels to Drop", 1);
    set.save_to(&file).unwrap();
    let loaded = Preferences::load_from(&file);
    assert_eq!(loaded, set, "loaded as saved");
    assert_eq!(sounds_percent(&loaded), 150);
    assert_eq!(crate::autosave::options(&std::fs::read_to_string(&file).unwrap()), (300_000, 3));
    let text = "hires_textures=1\nreg.MIP Levels to Drop=1\n";
    assert_eq!(Preferences::parse(text).extra.number("MIP Levels to Drop"), 0, "follows");
    assert_eq!(sounds_percent(&Preferences::original()), 100, "the constructor's 1.0");
    std::fs::remove_file(&file).unwrap();
}

/// The sliders' moves: the last value of each volume slider moved in a frame, none for the
/// others.
#[test]
fn the_volumes_follow_their_sliders() {
    let slid = [(SOUND_SLIDER, 40), (crate::preferences::MUSIC_SLIDER, 10), (SOUND_SLIDER, 45)];
    assert_eq!(live_volumes(&slid), (Some(45), Some(10)));
    assert_eq!(live_volumes(&[(MAX_SOUNDS_SLIDER, 12)]), (None, None));
}

/// Over a game: the options menu's button opens the screen on the video tab with the video
/// card, rendering system and resolution controls hidden; OK keeps what it holds in the file
/// and puts it in force in the session (the scroll speeds, the sound volume, ambient sounds,
/// the music) at once; Cancel keeps nothing and leaves the options in force; Restore Defaults
/// shows the options' constructor's values. Each returns to the game.
#[test]
fn the_screen_over_a_game_applies_on_ok() {
    let Some(form) = settings_form() else { return };
    let file = options_file("in-game");
    let forms = std::collections::BTreeMap::from([(crate::menus::SETTINGS_FORM, form)]);
    let library = crate::game_sounds::Library::default();
    let mut session = crate::session::Session::new();
    let mut speaker = crate::speaker::Speaker::new(&[], true);
    let pressed = |c: u32, s: &mut crate::session::Session, p: &mut crate::speaker::Speaker<'_>| {
        press_in_game(c, (&forms, &library), (s, p), &file)
    };
    assert!(pressed(OPEN_IN_GAME, &mut session, &mut speaker));
    assert_eq!(session.open, Some(crate::menus::SETTINGS_FORM));
    let form = &forms[&crate::menus::SETTINGS_FORM];
    assert_eq!(form.tab_shown(), Some(1), "the video tab");
    changed().show(form);
    assert!(pressed(OK, &mut session, &mut speaker));
    assert_eq!(session.open, None, "back to the game");
    assert_eq!(session.options.sound, 30, "in force");
    assert_eq!(session.options.side_setting(), 6.0, "the edge scroll at once");
    assert!(!session.options.extra.flag(AMBIENT));
    assert_eq!(Preferences::load_from(&file).sound, 30, "and kept");
    let kept = session.options;
    assert!(pressed(OPEN_IN_GAME, &mut session, &mut speaker));
    form.widgets.set_slider(SOUND_SLIDER, 90);
    assert!(pressed(CANCEL, &mut session, &mut speaker));
    assert_eq!((session.open, session.options), (None, kept), "Cancel keeps nothing");
    assert_eq!(Preferences::load_from(&file).sound, 30, "nor saves");
    assert!(pressed(OPEN_IN_GAME, &mut session, &mut speaker));
    assert!(pressed(crate::preferences::RESTORE_DEFAULTS, &mut session, &mut speaker));
    let shown = Preferences::read(form, &session.options);
    assert_eq!((shown.music, shown.grab_scroll), (65, 20), "the constructor's");
    assert!(!pressed(OK + 1000, &mut session, &mut speaker), "not the screen's");
    std::fs::remove_file(&file).unwrap();
}
