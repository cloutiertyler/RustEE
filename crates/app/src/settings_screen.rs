//! The Game Settings screen (form 5, `notes/interface.md` 10.1) beyond its volume, scroll and
//! mouse sliders and graphics options (`crate::preferences`, `crate::graphics_quality`): the
//! controls the original's form fills (`FUN_005c7eed` the audio tab, `FUN_005c8026` the
//! interface tab, `FUN_005c7e4a` the video tab's Show Blood) and its OK reads
//! (`ApplyGameOptionsForm_005c76a2`), and the screen opened over a running game from the options
//! menu's Game Settings button (`EEUIEGSEInGameOpen` 005c66f6, `EEUIEGSEInGameOk` 005c658c,
//! `EEUIEGSECancel` 005c64d1), whose OK puts every option in force at once.
//!
//! The options are kept as the registry keeps them (`crate::registry_options::Extra`): Show
//! Blood, Reverb Enabled (the music quality's High and Low), Max Number Of Sounds (percent),
//! Ambient Sounds, AutoSave In Milliseconds and Number Of AutoSaves.

use crate::preferences::Preferences;
use crate::widgets::Widgets;

/// The video tab's Show Blood check box (form index 13, `+0x34`).
pub const SHOW_BLOOD_CHECK: u32 = 158;
/// The audio tab's music quality Low radio button (form index 28, `+0x70`); High is
/// `crate::preferences::MUSIC_HIGH` (27) and Off `MUSIC_OFF` (29).
pub const MUSIC_LOW: u32 = 177;
/// The audio tab's Max # Sounds slider (form index 39, `+0x9c`, 0 to 200, starting at 100).
pub const MAX_SOUNDS_SLIDER: u32 = 187;
/// The audio tab's Test button (form index 65): `EEUIEGSETestSoundVolume` 005c6f4b plays one
/// of four `dbsounds` records, chosen by `rand()`, at full volume
/// (`crate::interface_sounds::volume_test`).
pub const TEST_SOUND: u32 = 447;
/// The audio tab's Ambient Sounds check box (form index 66, `+0x108`).
pub const AMBIENT_CHECK: u32 = 804;
/// The interface tab's autosave sliders (form indices 91 and 94: minutes 0 to 20, saves to keep
/// 1 to 100) and the number labels beside them (92 and 95), which the filler sets
/// (`FUN_005c8026` passes each value to the label's number setter, `PTR_00823eb8`).
pub const AUTOSAVE_MINUTES_SLIDER: u32 = 3073;
pub const AUTOSAVE_MINUTES_LABEL: u32 = 3074;
pub const AUTOSAVES_SLIDER: u32 = 3076;
pub const AUTOSAVES_LABEL: u32 = 3077;
/// The question Restore Defaults asks first (`EEUIEGSERestoreDefault` 005c6ecb: string 0x2156
/// through `FUN_0065c6e5`, a Yes and No box whose Yes runs `ApplyDefaultGameSettingsToForm_005c7bca`).
pub const RESTORE_QUESTION: u32 = 0x2156;
/// The options menu's Game Settings button ("IGO Game Settings Button", form 28's index 9).
pub const OPEN_IN_GAME: u32 = 2980;
/// What the in-game opening hides (`EEUIEGSEInGameOpen` 005c66f6 calls slot `0x68` with 0 on
/// form indices 6, 5, 8, 7, 10 and 9): the video card's label and combo box, the rendering
/// system's label and list, the screen resolution's label and list; and what it shows (index
/// 106, slot `0x68` with 1): "GS Can't Change Res in Game Warning", string 32809.
pub const VIDEO_CONTROLS: [u32; 6] = [150, 151, 152, 153, 154, 155];
pub const IN_GAME_WARNING: u32 = 3355;
pub const WARNING_STRING: u32 = 32809;

/// The autosave interval's slider counts minutes (`FUN_005c76a2`: the value times 60,000).
const MINUTE_MILLISECONDS: u32 = 60_000;

pub const SHOW_BLOOD: &str = "Show Blood";
pub const REVERB: &str = "Reverb Enabled";
pub const MAX_SOUNDS: &str = "Max Number Of Sounds (percent)";
pub const AMBIENT: &str = "Ambient Sounds";
pub const AUTOSAVE_INTERVAL: &str = crate::autosave::INTERVAL_OPTION;
pub const AUTOSAVE_COUNT: &str = crate::autosave::COUNT_OPTION;

/// Shows the options' remaining controls in `widgets`: the music quality by Reverb Enabled
/// (High when on, Low when off) and Off over it when the music is off (`FUN_005c7eed`); the
/// Max # Sounds slider at the percentage's hundredths; Ambient Sounds and Show Blood; the
/// autosave interval in whole minutes and the count (`FUN_005c8026`).
pub fn show(widgets: &Widgets, preferences: &Preferences) {
    let extra = &preferences.extra;
    let quality = if extra.flag(REVERB) { crate::preferences::MUSIC_HIGH } else { MUSIC_LOW };
    widgets.set_checked(quality, true);
    if !preferences.music_on {
        widgets.set_checked(crate::preferences::MUSIC_OFF, true);
    }
    let sounds = crate::registry_options::hundredths_of(extra.real(MAX_SOUNDS), false);
    widgets.set_slider(MAX_SOUNDS_SLIDER, i32::try_from(sounds).unwrap_or(i32::MAX));
    widgets.set_checked(AMBIENT_CHECK, extra.flag(AMBIENT));
    widgets.set_checked(SHOW_BLOOD_CHECK, extra.flag(SHOW_BLOOD));
    let minutes = extra.number(AUTOSAVE_INTERVAL) / MINUTE_MILLISECONDS;
    widgets.set_slider(AUTOSAVE_MINUTES_SLIDER, i32::try_from(minutes).unwrap_or(i32::MAX));
    let count = extra.number(AUTOSAVE_COUNT);
    widgets.set_slider(AUTOSAVES_SLIDER, i32::try_from(count).unwrap_or(i32::MAX));
    assert!(widgets.checked(AMBIENT_CHECK).is_none_or(|c| c == extra.flag(AMBIENT)), "shown");
    assert!(
        widgets.checked(crate::preferences::MUSIC_OFF).is_none_or(|o| o != preferences.music_on),
        "music off shows"
    );
}

/// The options' remaining controls as OK reads them into `kept`'s (`FUN_005c76a2`): Show
/// Blood and Ambient Sounds as checked; Reverb Enabled on with High checked, off with Low,
/// else as kept; the Max # Sounds slider times 0.01 (`008265b4`); the interval's minutes times
/// 60,000 and the count as they stand. The MIP levels follow Hi-Res Textures: both 0 when it
/// is checked, else 1 (`DAT_00919414`, `DAT_00919430`).
pub fn read(widgets: &Widgets, kept: &Preferences) -> crate::registry_options::Extra {
    let mut extra = kept.extra;
    if let Some(blood) = widgets.checked(SHOW_BLOOD_CHECK) {
        extra.set_flag(SHOW_BLOOD, blood);
    }
    if let Some(ambient) = widgets.checked(AMBIENT_CHECK) {
        extra.set_flag(AMBIENT, ambient);
    }
    if widgets.checked(crate::preferences::MUSIC_HIGH) == Some(true) {
        extra.set_flag(REVERB, true);
    } else if widgets.checked(MUSIC_LOW) == Some(true) {
        extra.set_flag(REVERB, false);
    }
    if let Some(sounds) = widgets.slider(MAX_SOUNDS_SLIDER) {
        #[allow(clippy::cast_precision_loss, reason = "a slider's value, 0 to 200")]
        extra.set_real(MAX_SOUNDS, sounds as f32 * 0.01);
    }
    if let Some(minutes) = widgets.slider(AUTOSAVE_MINUTES_SLIDER) {
        let minutes = u32::try_from(minutes).unwrap_or(0);
        extra.set_number(AUTOSAVE_INTERVAL, minutes.saturating_mul(MINUTE_MILLISECONDS));
    }
    if let Some(count) = widgets.slider(AUTOSAVES_SLIDER) {
        extra.set_number(AUTOSAVE_COUNT, u32::try_from(count).unwrap_or(0));
    }
    if let Some(textures) = widgets.checked(crate::graphics_quality::CHECKS[2]) {
        extra.set_number("MIP Levels to Drop", u32::from(!textures));
        extra.set_number("Terrain MIP Levels to Drop", u32::from(!textures));
    }
    assert!(extra.number(AUTOSAVE_INTERVAL) % MINUTE_MILLISECONDS == 0 || extra == kept.extra);
    assert!(extra.real(MAX_SOUNDS).is_finite(), "a percentage");
    extra
}

/// The number labels beside the autosave sliders, as their values stand: the minutes and the
/// count (`FUN_005c8026` sets them as the form fills) **[likely: the original's sliders update
/// them as they move; the event that does so is not read]**. None off the interface tab.
pub fn numbers(form: &crate::hud::Hud) -> Vec<(u32, String)> {
    if form.tab_shown() != Some(3) {
        return Vec::new();
    }
    let widgets = &form.widgets;
    let mut shown = Vec::new();
    for (slider, label) in
        [(AUTOSAVE_MINUTES_SLIDER, AUTOSAVE_MINUTES_LABEL), (AUTOSAVES_SLIDER, AUTOSAVES_LABEL)]
    {
        if let Some(value) = widgets.slider(slider) {
            shown.push((label, value.to_string()));
        }
    }
    assert!(shown.len() <= 2, "two labels");
    assert!(shown.iter().all(|(_, t)| !t.is_empty()), "a number each");
    shown
}

/// The percentage of the mixer's voices the Max # Sounds option asks for: its float times 100,
/// rounded (the original's `SetMaxChannels(max(8, round(channels × percent)))`, `FUN_005c76a2`
/// and the sound manager's start, part-028).
pub fn sounds_percent(preferences: &Preferences) -> u32 {
    let percent = crate::registry_options::hundredths_of(preferences.extra.real(MAX_SOUNDS), false);
    assert!(percent < 1 << 20, "a percentage");
    assert!(preferences.extra.real(MAX_SOUNDS) >= 0.0 || percent == 0 || percent > 1 << 19);
    percent
}

/// A frame of the screen's own controls (the main menu's and the game's): a tab shows its
/// group, a preset or graphics option follows (`crate::graphics_quality::follow`), and the
/// sliders follow the mouse. Returns the sliders moved, with their values.
pub fn controls(
    form: &crate::hud::Hud,
    changes: &[Change],
    events: &[platform::Event],
    (size, graphics): ((u32, u32), &crate::graphics_quality::Graphics),
) -> Vec<(u32, i32)> {
    for (position, _) in changes {
        let tab = crate::preferences::TAB_GROUPS.iter().find(|(c, _)| c == position);
        if let Some((_, group)) = tab {
            form.show_tab(Some(*group));
        }
        crate::graphics_quality::follow(&form.widgets, *position, graphics);
    }
    let slid = form.slide(events, size);
    assert!(slid.len() <= events.len(), "a move per event at most");
    assert!(changes.len() <= events.len(), "a change per event at most");
    slid
}

/// The volumes a frame's slider moves put in force at once, as the original's sliders do:
/// the music's (`EEUIEGSEMusicVolumeSlider` 005c68b7, the conductor's volume) and the sounds'
/// (`EEUIEGSESoundVolumeSlider` 005c6f19, the master volume), each the value over 100.
/// Returns the (sound, music) volumes moved to.
pub fn live_volumes(slid: &[(u32, i32)]) -> (Option<i32>, Option<i32>) {
    let find = |slider: u32| slid.iter().rev().find(|(p, _)| *p == slider).map(|(_, v)| *v);
    let sound = find(crate::preferences::SOUND_SLIDER);
    let music = find(crate::preferences::MUSIC_SLIDER);
    assert!(sound.is_none_or(|v| (0..=100).contains(&v)), "the slider's range");
    assert!(music.is_none_or(|v| (0..=100).contains(&v)), "the slider's range");
    (sound, music)
}

/// Opens the screen over a running game (`EEUIEGSEInGameOpen` 005c66f6): the options kept,
/// shown in `form` on the video tab, with the video card, rendering system and resolution
/// controls hidden and the warning that the resolution cannot change in a game shown in
/// their place. Returns the options as opened, which Cancel puts back.
pub fn open_in_game(form: &crate::hud::Hud, options: &std::path::Path) -> Preferences {
    let kept = Preferences::load_from(options);
    kept.show(form);
    form.widgets.set_checked(crate::preferences::VIDEO_TAB, true);
    form.show_tab(Some(1));
    for control in VIDEO_CONTROLS {
        form.widgets.set_hidden(control, true);
    }
    form.widgets.set_hidden(IN_GAME_WARNING, false);
    form.hide_captions(&VIDEO_CONTROLS);
    assert_eq!(form.tab_shown(), Some(1), "the video tab");
    assert_eq!(Preferences::read(form, &kept), kept, "shown as kept");
    kept
}

/// OK over a game (`EEUIEGSEInGameOk` 005c658c, which runs `FUN_005c76a2`): the options the
/// screen holds, kept in the file `options`. The resolution and renderer cannot change in a
/// game, so they stay as `opened` had them. Returns the options now in force.
pub fn ok_in_game(
    form: &crate::hud::Hud,
    opened: &Preferences,
    options: &std::path::Path,
) -> Preferences {
    let read = Preferences::read(form, opened);
    // The file may have changed since the screen opened (the window's place): only the
    // screen's options are taken from it.
    let mut kept = Preferences::load_from(options);
    let (window, resolution, monitor) = (kept.window, kept.resolution, kept.monitor);
    kept = Preferences { window, resolution, monitor, ..read };
    if let Err(error) = kept.save_to(options) {
        eprintln!("options: {error}");
    }
    assert!(kept.renderer == opened.renderer, "the renderer stays in a game");
    assert_eq!(kept.sound, read.sound, "the screen's options");
    kept
}

/// Puts `options` in force in a running game, `before` being those in force until now: the
/// sound volume (the master volume), the music's volume and reverb, music on or off, the
/// number of sounds when it changed, and Ambient Sounds, as `FUN_005c76a2` sets each live; the
/// scroll speeds, shadows and clouds are read from the session each frame, and the mouse's
/// options from the file as it is written (`crate::mouse_options`).
pub fn apply(
    options: &Preferences,
    before: &Preferences,
    (session, speaker): (&mut crate::session::Session, &mut crate::speaker::Speaker<'_>),
) {
    speaker.set_volume_percent(u32::try_from(options.sound).unwrap_or(100));
    if let Some(music) = speaker.music.as_mut() {
        music.set_volume_percent(u32::try_from(options.music).unwrap_or(100));
        music.reverb_on = options.extra.flag(REVERB);
    }
    // A new count of channels starts the mixer silent, so it is set only when it changes
    // **[port: the original sets it on every OK]**.
    if sounds_percent(options) != sounds_percent(before) {
        speaker.set_channels_percent(sounds_percent(options));
    }
    if let Some(sounds) = session.sounds.as_mut() {
        sounds.ambient_on = options.extra.flag(AMBIENT);
    }
    session.music_on = options.music_on;
    session.options = *options;
    assert_eq!(session.music_on, options.music_on, "in force");
    assert!(session.sounds.as_ref().is_none_or(|s| s.ambient_on == options.extra.flag(AMBIENT)));
}

/// A check box or radio button a click changed (`crate::hud::Hud::widget_clicks`).
type Change = (u32, view::controls::Trigger);

/// The forms over a game, by `dbuiforms` id (`crate::hud::Dressing::forms`).
type Forms = std::collections::BTreeMap<i32, crate::hud::Hud>;

/// A press on the options menu's Game Settings button or on the screen over a game, by
/// `dbuicontrols` position: the button opens it (paused over the network as the options
/// menu is, `crate::network_pause`); OK keeps and applies what it holds; Cancel puts back what
/// the sliders changed (`EEUIEGSECancel` 005c64d1); either returns to the game
/// (`PostThreadMessage419_00661db4`). Restore Defaults shows the options' constructor's values
/// and Test plays a test sound. Returns whether the press was the screen's.
pub fn press_in_game(
    control: u32,
    (forms, library): (&Forms, &crate::game_sounds::Library),
    (session, speaker): (&mut crate::session::Session, &mut crate::speaker::Speaker<'_>),
    options: &std::path::Path,
) -> bool {
    let Some(form) = forms.get(&crate::menus::SETTINGS_FORM) else { return false };
    let showing = session.open == Some(crate::menus::SETTINGS_FORM);
    match control {
        OPEN_IN_GAME => {
            session.adapters = platform::network_adapters();
            session.settings_opened = Some(open_in_game(form, options));
            session.open = Some(crate::menus::SETTINGS_FORM);
        }
        crate::preferences::OK if showing => {
            let opened = session.settings_opened.take().unwrap_or(session.options);
            let before = session.options;
            let kept = ok_in_game(form, &opened, options);
            apply(&kept, &before, (session, speaker));
            session.open = None;
        }
        crate::preferences::CANCEL if showing => {
            session.settings_opened = None;
            let before = session.options;
            apply(&before, &before, (session, speaker));
            session.open = None;
        }
        crate::preferences::RESTORE_DEFAULTS if showing => {
            Preferences::original().show(form);
        }
        TEST_SOUND if showing => {
            // The original draws from the C library's `rand()`; the port from the clock.
            let draw = u32::try_from(session.now_ms() & 0x7fff).unwrap_or(0);
            if let Some(entry) = library.entry(crate::interface_sounds::volume_test(draw)) {
                speaker.start(&entry.name, sound::Cue::plain(sound::FULL));
            }
        }
        _ => return false,
    }
    assert!(session.open.is_none() || session.open == Some(crate::menus::SETTINGS_FORM));
    assert!(session.open.is_some() || session.settings_opened.is_none(), "closed, forgotten");
    true
}

/// A frame of the screen over a game: its tabs, graphics options and sliders
/// ([`controls`]), the volumes in force as their sliders move ([`live_volumes`]).
pub fn frame_in_game(
    form: &crate::hud::Hud,
    (changes, events, size): (&[Change], &[platform::Event], (u32, u32)),
    session: &mut crate::session::Session,
    speaker: &mut crate::speaker::Speaker<'_>,
) {
    // The network adapter combo's clicks: its choice is kept in the options the screen opened
    // with, which OK then saves (`ok_in_game`).
    let lines = crate::network_adapters::lines(form.strings(), &session.adapters);
    if let Some(opened) = session.settings_opened.as_mut() {
        crate::network_adapters::click(form, &mut opened.extra, &lines, (events, size));
    }
    let graphics =
        session.settings_opened.as_ref().map_or(&session.options.graphics, |o| &o.graphics);
    let slid = controls(form, changes, events, (size, graphics));
    let (sound, music) = live_volumes(&slid);
    if let Some(sound) = sound {
        speaker.set_volume_percent(u32::try_from(sound).unwrap_or(100));
    }
    if let (Some(music), Some(playing)) = (music, speaker.music.as_mut()) {
        playing.set_volume_percent(u32::try_from(music).unwrap_or(100));
    }
    assert_eq!(session.open, Some(crate::menus::SETTINGS_FORM), "the screen shows");
    assert!(slid.len() <= events.len(), "a move per event at most");
}

#[cfg(test)]
mod tests;
