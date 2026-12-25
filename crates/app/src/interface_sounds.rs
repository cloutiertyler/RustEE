//! The interface's sounds (`notes/sound.md` 8): the click of every button, check box and radio
//! button, the command panel's choice sound, the chat's arrival sound, the options form's volume
//! test, and the lobby's button click. The simulation never reads them: they come from what the
//! person pressed or what arrived, and play through the speaker.
//!
//! A button's sound is its record's `sound_file` (`sounds\button1.wav` to `button5.wav`),
//! loaded by `UIButton::SetButtonDownSound` (1006542e) and played at full volume, centred, by
//! `UIButton::ButtonDown` (10064f39) as the left button goes down on the control, not when it
//! comes up. Moving off a held button and back plays nothing (`MouseMove` 1006537e takes the
//! other virtual, which only draws it pressed). The interface's sounds that are `dbsounds`
//! records (0x207, 0x208 and the rest below) play from the handlers of the game's own controls,
//! each in its place (`crate::game_sounds`, `crate::main`).

/// The most sounds queued between two takes: a frame's presses are a few, and a queue that
/// nothing takes (a form whose owner does not listen) does not grow.
pub const QUEUE_MAX: usize = 64;

/// The `dbsounds` record the command panel plays when a press is accepted (`EEUIFMGStatusButton`
/// `ButtonUp` 006573d3 after its order, and `ExecuteCommand` 00658176; the placement and heal
/// aims 0064f72a, 0064f86c, 0064f92a, 0064fb30), the same `0x207` the unit icons play.
pub const ACCEPTED: u16 = crate::game_sounds::CHOSEN;
/// The record an in-game chat line from another player plays (`EEMInGameChat::Execute` 004b78c7,
/// `EESoundObject::PlayDefault`).
pub const CHAT_ARRIVAL: u16 = 0x3ae;
/// The four records the options form's sound-volume test chooses from at random
/// (`EEUIEGSETestSoundVolume::ProcessEvent` 005c6f4b: `rand() % 4` of 0x34, 0x47, 0xa0, 0x17a).
pub const VOLUME_TEST: [u16; 4] = [0x34, 0x47, 0xa0, 0x17a];

/// The records the rules' noises play (`game::noises`): a gate's door, a garrisoning, a load, an
/// unload, an announced attack and flare.
pub const NOISE_RECORDS: [u16; 6] = [
    game::noises::GATE,
    game::noises::GARRISONED,
    game::noises::BOARDED,
    game::noises::UNLOADED,
    game::noises::ATTACK,
    game::noises::FLARE,
];

/// The files a game over the network plays, by base name: `Booted.wav` and `OutOfSynch.wav` when
/// a player is dropped (`EEServer::OnPlayerDropped` 004c34ad, `EEClient::OnPlayerDropped`
/// 004b02fc). `Resending.wav` has no player: `PlaySyncStatusSound` (004c3eb3, the server's slot 17)
/// is the only function naming it, and nothing calls the slot. Every call through the server's
/// pointer (`DAT_0091984c`) in the executable's machine code uses another one, and so does the
/// engine's `NESynchronousServer`.
pub const BOOTED: &str = "booted.wav";
pub const OUT_OF_SYNC: &str = "outofsynch.wav";
pub const NETWORK_FILES: [&str; 2] = [BOOTED, OUT_OF_SYNC];

/// The sound a removed player's removal plays, for everyone who hears of it
/// (`OnPlayerDropped`: unless the game is exiting, `Booted.wav`, or `OutOfSynch.wav` when the
/// removal is for being out of sync). A player who left on purpose is the game exiting for it,
/// and plays nothing **[likely: the flag's name is read from the wire's order]**.
pub fn removal_sound(reason: lockstep::wire::Removal) -> Option<&'static str> {
    use lockstep::wire::Removal;
    let sound = match reason {
        Removal::Left => None,
        Removal::OutOfSync => Some(OUT_OF_SYNC),
        Removal::Lost | Removal::Lagging | Removal::Absent | Removal::Kicked => Some(BOOTED),
    };
    assert!(sound.is_none_or(|s| NETWORK_FILES.contains(&s)), "a network file");
    sound
}

/// The Civilization Builder's two sounds (`LoadUISounds_00667e05` loads them from the strings
/// the static initializers 00667c96 and 00667cc8 build): `sounds\button1.wav` when a bonus moves
/// between the lists (`CivBuilderMoveToBought` 00667af4 and `MoveToAvailable` 00667b45, which
/// play `DAT_0094349c`) and `sounds\button2.wav` when a bonus cannot be bought
/// (`CivBuilderBuyUpgrade` 00668ddc plays `DAT_00943498`).
pub const CIV_MOVED: &str = "button1.wav";
pub const CIV_REFUSED: &str = "button2.wav";

/// Queues `name` (a `sound_file` base name) on `list` unless it is empty or the list is full.
pub fn queue(list: &mut Vec<String>, name: &str) {
    assert!(list.len() <= QUEUE_MAX, "a bounded queue");
    if !name.is_empty() && list.len() < QUEUE_MAX {
        list.push(name.to_owned());
    }
    assert!(list.len() <= QUEUE_MAX, "still bounded");
    assert!(name.is_empty() || list.len() <= QUEUE_MAX, "a sound queued or the queue full");
}

/// The volume test's record for the draw `draw` (a `rand()` result): the original takes it
/// modulo four.
pub fn volume_test(draw: u32) -> u16 {
    let record = VOLUME_TEST[(draw % 4) as usize];
    assert!(VOLUME_TEST.contains(&record), "one of the four");
    record
}

/// The staging room's event sounds, in the lobby's resources folder (`_LobbyResource.cfg`'s
/// `Sound:` lines): the room's players all ready (`FUN_007dc380` at 007dc3ca, the 0x944718
/// key), no longer all ready (007dc406, 0x944380) and a player joining the room (007da757,
/// 0x944448), each played through `FUN_00746c60` unless the lobby is muted or its staging sound
/// option (`FUN_00749600`) is clear.
pub const ALL_READY: &str = "AllReady.wav";
pub const ALL_NOT_READY: &str = "AllNotReady.wav";
pub const PLAYER_JOINED: &str = "PlayerJoined.wav";
/// Every lobby file the port loads.
pub const LOBBY_FILES: [&str; 4] = [LOBBY_CLICK, ALL_READY, ALL_NOT_READY, PLAYER_JOINED];
/// Seconds the lobby waits between two all-ready sounds (`FUN_007dc380`: `time(0)` against the
/// last, at least 15).
pub const ALL_READY_SECONDS: u64 = 15;

/// What the staging room holds that its sounds follow: how many people are in it, and whether
/// every seated person with a record is ready.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room {
    pub people: usize,
    pub all_ready: bool,
}

/// The lobby sounds for the room changing from `before` to `now` (`FUN_007da6xx`, a player
/// added to the room: `PlayerJoined`; `FUN_007dc380`, the ready check: `AllReady` when everyone
/// becomes ready, at most every [`ALL_READY_SECONDS`] seconds, `AllNotReady` when that
/// stops holding **[likely: the original's second test is read as the same edge]**). The first
/// sight of a room (`before` none) is silent.
pub fn room_sounds(
    before: Option<Room>,
    now: Room,
    seconds_since_ready: Option<u64>,
) -> Vec<&'static str> {
    let mut sounds = Vec::new();
    let Some(before) = before else { return sounds };
    if now.people > before.people {
        sounds.push(PLAYER_JOINED);
    }
    if now.all_ready
        && !before.all_ready
        && seconds_since_ready.is_none_or(|s| s >= ALL_READY_SECONDS)
    {
        sounds.push(ALL_READY);
    }
    if !now.all_ready && before.all_ready {
        sounds.push(ALL_NOT_READY);
    }
    assert!(sounds.len() <= 2, "a join and a ready change at most");
    assert!(!sounds.contains(&ALL_READY) || now.all_ready, "ready sounds when ready");
    sounds
}

/// Where the lobby's button click is: the skin's `ButtonClickSound: @ButtonClick`
/// (`_LobbySkin.cfg`) names `sounds\ButtonClick.wav` in the lobby's resources folder.
pub const LOBBY_CLICK: &str = "ButtonClick.wav";

#[cfg(test)]
mod tests {
    use super::*;
    use platform::{Button, Event};

    fn root() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    /// Presses the left button at `point` on `form`, as one frame's events, then lets go.
    fn press(form: &crate::hud::Hud, point: (i32, i32), size: (u32, u32)) -> Vec<String> {
        let down = [Event::MouseDown { button: Button::Left, x: point.0, y: point.1 }];
        form.track_press(&down, size);
        form.widget_clicks(&down, size);
        let sounds = form.take_press_sounds();
        // Holding, moving off the control and back, and letting go make no further sound.
        let held = [
            Event::MouseMoved { x: point.0 + 400, y: point.1 + 400 },
            Event::MouseMoved { x: point.0, y: point.1 },
            Event::MouseUp { button: Button::Left, x: point.0, y: point.1 },
        ];
        form.track_press(&held, size);
        form.widget_clicks(&held, size);
        assert!(form.take_press_sounds().is_empty(), "only the press down plays");
        sounds
    }

    /// Every menu form's every button that names a sound queues exactly that sound when the
    /// left button goes down on it (`UIButton::ButtonDown`), and none as it moves off, back or
    /// up; the main menu's buttons are `button3.wav`. Reads the user's data and skips without.
    #[test]
    fn every_menu_button_queues_its_sound_as_it_goes_down() {
        if !root().join("game/data/db/dbuicontrols.dat").exists() {
            eprintln!("no user data; skipping");
            return;
        }
        let size = (1024, 768);
        let (mut pressed, mut main_menu) = (0, 0);
        for form in crate::menus::SHOWN {
            let Ok(hud) = crate::hud::Hud::load(&root(), form) else { continue };
            for (position, point) in hud.sounding_centres(size) {
                let sounds = press(&hud, point, size);
                if sounds.len() == 1 && hud.control_sound(position) == Some(sounds[0].as_str()) {
                    pressed += 1;
                    main_menu += usize::from(form == 12 && sounds[0] == "button3.wav");
                }
                assert!(sounds.len() <= 1, "one sound a press: {sounds:?} on {position}");
            }
        }
        assert!(pressed >= 40, "the menus' buttons all sound: {pressed}");
        assert!(main_menu >= 4, "the main menu's buttons play button3.wav: {main_menu}");
    }

    /// A check box or radio button queues its sound as the left button goes down on it, in the
    /// settings form (form 5), whose boxes name `button1.wav`.
    #[test]
    fn check_boxes_and_radio_buttons_queue_their_sound_as_they_go_down() {
        if !root().join("game/data/db/dbuicontrols.dat").exists() {
            eprintln!("no user data; skipping");
            return;
        }
        let Ok(hud) = crate::hud::Hud::load(&root(), crate::menus::SETTINGS_FORM) else { return };
        let size = (1024, 768);
        let boxes = hud.widgets.items().iter().filter(|w| !w.sound.is_empty()).count();
        assert!(boxes >= 10, "the settings form has boxes that sound: {boxes}");
        let mut played = 0;
        for position in
            hud.widgets.items().iter().filter(|w| !w.sound.is_empty()).map(|w| w.position)
        {
            hud.show_tab(None);
            let Some(point) = hud.widget_centre(position, size) else { continue };
            let sounds = press(&hud, point, size);
            if sounds == ["button1.wav"] {
                played += 1;
            }
        }
        assert!(played >= 1, "a pressed box plays button1.wav");
    }

    /// Queuing keeps order, skips empty names and stops at the bound.
    #[test]
    fn the_queue_is_ordered_and_bounded() {
        let mut list = Vec::new();
        queue(&mut list, "button1.wav");
        queue(&mut list, "");
        queue(&mut list, "button3.wav");
        assert_eq!(list, ["button1.wav", "button3.wav"], "in order, none empty");
        for _ in 0..QUEUE_MAX * 2 {
            queue(&mut list, "button2.wav");
        }
        assert_eq!(list.len(), QUEUE_MAX, "full and no more");
    }

    /// The lobby's room sounds: nothing at the first sight, a join sounds `PlayerJoined`, everyone
    /// ready sounds `AllReady` (not twice within 15 s), and ceasing to be all ready `AllNotReady`.
    #[test]
    fn the_room_sounds_follow_its_changes() {
        let room = |people, all_ready| Room { people, all_ready };
        assert!(room_sounds(None, room(2, true), None).is_empty(), "the first sight is silent");
        assert_eq!(room_sounds(Some(room(1, false)), room(2, false), None), [PLAYER_JOINED]);
        assert!(room_sounds(Some(room(2, false)), room(1, false), None).is_empty(), "a leaver");
        assert_eq!(room_sounds(Some(room(2, false)), room(2, true), None), [ALL_READY]);
        assert_eq!(room_sounds(Some(room(2, false)), room(2, true), Some(15)), [ALL_READY]);
        assert!(room_sounds(Some(room(2, false)), room(2, true), Some(14)).is_empty(), "too soon");
        assert_eq!(room_sounds(Some(room(2, true)), room(2, false), Some(1)), [ALL_NOT_READY]);
        assert_eq!(
            room_sounds(Some(room(1, false)), room(2, true), None),
            [PLAYER_JOINED, ALL_READY],
            "both at once"
        );
    }

    /// A removal sounds `Booted.wav`, or `OutOfSynch.wav` when for being out of sync, and a
    /// player who left on purpose none (`OnPlayerDropped`).
    #[test]
    fn a_removal_sounds_by_its_reason() {
        use lockstep::wire::Removal;
        assert_eq!(removal_sound(Removal::OutOfSync), Some(OUT_OF_SYNC));
        for reason in [Removal::Lost, Removal::Lagging, Removal::Absent] {
            assert_eq!(removal_sound(reason), Some(BOOTED));
        }
        assert_eq!(removal_sound(Removal::Left), None);
    }

    /// Every record the rules' noises play, and the Civilization Builder's and network's files,
    /// name a sound in the user's data (`dbsounds` and `sounds\`). Reads the user's data and
    /// skips without.
    #[test]
    fn the_noises_and_files_name_real_sounds() {
        if !root().join("game/data/db/dbsounds.dat").exists() {
            eprintln!("no user data; skipping");
            return;
        }
        let table = crate::game_sounds::load_sounds(&root());
        for record in NOISE_RECORDS {
            let entry = table.get(usize::from(record)).and_then(Option::as_ref);
            let name = entry.map(|e| e.name.clone()).unwrap_or_default();
            assert!(!name.is_empty(), "record {record:#x} names a file");
            assert!(
                root().join("game/data/sounds").join(&name).exists(),
                "record {record:#x}: {name}"
            );
        }
        for file in NETWORK_FILES.iter().chain(&[CIV_MOVED, CIV_REFUSED]) {
            assert!(root().join("game/data/sounds").join(file).exists(), "{file}");
        }
    }

    /// The volume test takes the draw modulo four, as the original's `rand() % 4`.
    #[test]
    fn the_volume_test_takes_the_draw_modulo_four() {
        assert_eq!(volume_test(0), 0x34);
        assert_eq!(volume_test(5), 0x47);
        assert_eq!(volume_test(14), 0xa0);
        assert_eq!(volume_test(0x7fff), 0x17a);
    }
}
