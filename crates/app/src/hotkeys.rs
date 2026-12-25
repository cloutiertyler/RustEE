//! The in-game form's own hot keys (`notes/interface.md` 9): the keys the original binds when it
//! builds the main game form (`EEUIFMainGame::EEUIFMainGame` 0064c8b0, through
//! `UIForm::AddHotKey` 1007001c), beside the command panel's letters (`dbuihotkey`, ported in
//! `crate::panel`) and the saved groups' digits (`crate::select`).
//!
//! Each binding is a DirectInput scan code and the modifier held with it (the game's codes
//! 0xe0 Control, 0xe1 Shift, 0xe2 Alt; none for a bare key). The keys here are those whose
//! actions the port has: the idle units, cycling a building type, the game's speed, the chat
//! and options forms, the stances, Alt with a digit, Space's events and the period's follow,
//! Page Up's chat log, F2's zoom mode, F3's pause and F11's clock, B, A, F and D's airplanes,
//! Delete and Shift+Delete, F4's quick save and loads, and Z with two modifiers, the attack on
//! the person. The rest of the form's keys: Shift alone, the shift mode, is `crate::shift_mode`'s
//! (`notes/camera_input.md` 5); F1 returns to the scenario editor only from a scenario the editor
//! tests (`EEUIEMGEnterScenarioEditor::ProcessEvent` 00649c49 asks the interface's `+0x13c` or the
//! form's `+0x5d4`: [`Hotkey::Editor`], leaving a game the editor's test play started), and the
//! grave key turns the camera only in the editor's isometric mode, so it acts nowhere in play.

/// The modifiers held, as the platform reports them going down and up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
}

/// The one modifier a binding asks for, or none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum With {
    Nothing,
    Shift,
    Control,
    Alt,
    /// Control with Alt, as the attack-player key binds (`AddHotKey` with two modifier codes).
    ControlAlt,
    /// Control with Shift, as the same key's second binding.
    ControlShift,
}

impl With {
    /// The binding `held` matches: exactly its modifiers, which are none, one, or Control with
    /// Alt or Shift (the only pairs bound).
    fn of(held: Modifiers) -> Option<With> {
        let count = u8::from(held.shift) + u8::from(held.control) + u8::from(held.alt);
        let found = match (count, held.shift, held.control) {
            (0, _, _) => With::Nothing,
            (1, true, _) => With::Shift,
            (1, _, true) => With::Control,
            (1, _, _) => With::Alt,
            (2, true, true) => With::ControlShift,
            (2, false, true) => With::ControlAlt,
            _ => return None,
        };
        assert!(count <= 3, "three modifiers");
        assert!(found != With::Nothing || count == 0, "nothing only when nothing is held");
        assert!(found != With::Alt || held.alt, "Alt only when held");
        assert!(count != 2 || held.control, "a pair is Control's");
        Some(found)
    }
}

/// What a hot key does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hotkey {
    /// Tab: the next idle citizen; with Shift, added to the selection
    /// (`EEUIEHKUnitSelection` 005d8bf0 with its citizens flag `+0x10`).
    IdleCitizen { add: bool },
    /// Comma: the next idle military unit (its flag `+0x11`).
    IdleMilitary { add: bool },
    /// The next of the person's units of these object types (`dbobjects` positions, the
    /// class's `+0x4b8`; −1 for none), as above.
    Cycle { objects: [i32; 2], add: bool },
    /// The keypad's + and −: the game's speed a step up or down (`EEUIEMGChangeGameSpeed`
    /// 0064a2a3, bound to scan codes 0x4e and 0x4a only). The main row's = and − do the same:
    /// the port's addition, for keyboards with no keypad (the original binds nothing there).
    Speed { faster: bool },
    /// Shift with the keypad's + or − (or the main row's): while a replay is watched, a minute
    /// of it on or back **[port]**: the original plays no recordings (`notes/recorded_games.md`).
    Seek { forward: bool },
    /// Return: the chat form (form 18; the handler at 00649a13).
    Chat,
    /// F10, as it comes up: the in-game options form (`EEUIEMGDisplayOptions` 00649a6f).
    Options,
    /// Alt with S, D, G or A: the selection's stance (the handler at 0064a394 sends message
    /// 0x9e, `EEMSetUnitBehavior`): Scout 0, Stand Ground 1, Guard 2, Aggressive 5.
    Stance(u8),
    /// Alt with a digit: saved group 0 to 9 selected and the camera centred on it
    /// (`EEUIEHKSelectGroup` with its flag set).
    CentreGroup(u8),
    /// Space: the camera to the person's next event (the handler at 005d8af8, `EEAPlayerEvent`;
    /// `crate::camera_keys`).
    NextEvent,
    /// The period: the camera follows the selection's first unit (the handler at 0064a1b3).
    Follow,
    /// Page Up: the chat log form (form 29; the handler at 0064a58d, vtable 00834910, posts
    /// `UIManager::GetFormByID(0x1d)` to the interface thread as message 0x414).
    ChatLog,
    /// F3: pause or resume the game (the handler at 00649f9a queues the action of vtable
    /// 00830e94, whose `Execute` 004064f1 toggles `DAT_00918ea2`, the person's pause).
    Pause,
    /// F2: the camera's next zoom mode, its name on the chat log
    /// (`EEUIEMGTogglePerspective::ProcessEvent` 0064a20d, vtable 008347f8;
    /// `view::scene::ZoomMode::next`).
    ZoomMode,
    /// Alt+F: aim a flare (`EEUIEMGFlareMode::ProcessEvent` 00649b51: the UI mode 0x12, with
    /// the Cancel UI Mode button shown; `main::flare_aim`).
    Flare,
    /// Control with Alt and Z, or Control with Shift and Z: the attack-player key
    /// (`EEUIEMGAttackPlayer::ProcessEvent` 0064a0b9, built at 0064c8b0 with the handler's byte
    /// `+0x10` 0 for Alt and 1 for Shift), which sends `EEMAttackPlayers` (0x70) unless a replay
    /// plays; `defend` is the byte.
    AttackPlayers { defend: bool },
    /// B, A, F and D, bare or with Shift: the person's nearest airplane of kind 0 to 3
    /// selected, or with Shift added (`EEUIESelectClosestAircraft` 005d9090,
    /// `crate::aircraft_keys`).
    Aircraft { kind: u8, add: bool },
    /// F5: the next see-through mode, its line on the chat log
    /// (`EEUIEMGToggleShowHiddenUnits::ProcessEvent` 0064a102, vtable 0082f6d8;
    /// `crate::see_through`).
    SeeThrough,
    /// F11: the game clock label's next mode (the handler at 0064a050 steps the main game
    /// form's `+0x5d8` from 0 to 1, 1 to 2 and 2 back to 0; `crate::clock`).
    Clock,
    /// Delete: the selection's first unit deleted, with Shift every selected unit (the handler
    /// at 0064a084, vtable 008348c0, sends `EEMKillUnit` 0x5c with its byte `+0xc` as the mode,
    /// which `Execute` 004b7ed0 reads: 0 the group's leader, else every member).
    Delete { all: bool },
    /// F4: a quick save (`+0xc` 0), with Shift the last quick save loaded (1), with Control the
    /// last automatic save (2) (`EEUIEMGInGameLoadAndSave::ProcessEvent` 00649d51, vtable
    /// 008347e4; `crate::quick_save`).
    SaveOrLoad(crate::quick_save::Key),
    /// F1: back to the scenario editor from a game the editor started
    /// (`EEUIEMGEnterScenarioEditor::ProcessEvent` 00649c49, bound between Space's 0x39 and
    /// F2's 0x3c at 0064c8b0), single player and no replay playing; `main` acts only
    /// when the session says `from_editor`.
    Editor,
}

/// The town's buildings: H takes the Town Center and the Capitol together (the handler's case
/// for object type 0x23).
const TOWN: [i32; 2] = [35, 41];

/// Control with a letter cycles one building type: the letter's scan code and the object type
/// (0064c8b0 binds each with `EEUIEHKUnitSelection` and the type at `+0xc`).
const BUILDINGS: [(u8, i32); 14] = [
    (0x1e, 54),  // A: archery range
    (0x30, 34),  // B: barracks
    (0x2e, 63),  // C: siege factory
    (0x20, 36),  // D: dock
    (0x21, 68),  // F: tank factory
    (0x22, 52),  // G: granary
    (0x17, 67),  // I: missile base
    (0x31, 43),  // N: settlement
    (0x10, 66),  // Q: airport
    (0x13, 69),  // R: cyber factory
    (0x1f, 64),  // S: stable
    (0x2f, 65),  // V: navy yard
    (0x2d, 586), // X: cyber laboratory
    (0x15, 39),  // Y: temple
];

/// Alt with a letter sets a stance: S, D, G, A.
const STANCES: [(u8, u8); 4] = [(0x1f, 0), (0x20, 1), (0x22, 2), (0x1e, 5)];

/// The digits' scan codes, 1 to 9 then 0, for saved groups 0 to 9.
const DIGITS: core::ops::RangeInclusive<u8> = 0x02..=0x0b;

/// The order the main game form adds each Control letter in (`EEUIFMainGame::EEUIFMainGame`
/// 0064c8b0's calls to `UIForm::AddHotKey`, counted from 1 after the digits' forty), parallel to
/// [`BUILDINGS`].
const BUILDING_ORDER: [u8; 14] = [37, 38, 39, 40, 42, 43, 45, 46, 47, 48, 49, 50, 51, 52];

const _: () = assert!(BUILDINGS.len() == 14 && STANCES.len() == 4);
const _: () = assert!(BUILDING_ORDER.len() == BUILDINGS.len());
const _: () = assert!(*DIGITS.end() - *DIGITS.start() == 9, "ten digits");

/// The hot key bound to scan code `code` with `held`, if any. A binding asks for exactly its
/// own modifier: Shift+Tab is not Tab **[likely: `UIHotKey` compares the modifier state]**.
pub fn find(code: u8, held: Modifiers) -> Option<Hotkey> {
    let with = With::of(held)?;
    let found = match (code, with) {
        (DELETE_CODE, With::Nothing | With::Shift) => Hotkey::Delete { all: with == With::Shift },
        (0x3e, With::Nothing) => Hotkey::SaveOrLoad(crate::quick_save::Key::Save),
        (0x3e, With::Shift) => Hotkey::SaveOrLoad(crate::quick_save::Key::LoadQuick),
        (0x3e, With::Control) => Hotkey::SaveOrLoad(crate::quick_save::Key::LoadAuto),
        (0x0f, With::Nothing | With::Shift) => Hotkey::IdleCitizen { add: with == With::Shift },
        (0x33, With::Nothing | With::Shift) => Hotkey::IdleMilitary { add: with == With::Shift },
        (0x23, With::Nothing) => Hotkey::Cycle { objects: TOWN, add: false },
        (0x4e | 0x0d, With::Nothing) => Hotkey::Speed { faster: true },
        (0x4a | 0x0c, With::Nothing) => Hotkey::Speed { faster: false },
        (0x4e | 0x0d, With::Shift) => Hotkey::Seek { forward: true },
        (0x4a | 0x0c, With::Shift) => Hotkey::Seek { forward: false },
        (0x1c | 0x9c, With::Nothing) => Hotkey::Chat,
        (0x44, With::Nothing) => Hotkey::Options,
        (0x39, With::Nothing) => Hotkey::NextEvent,
        (0x34, With::Nothing) => Hotkey::Follow,
        (0xc9, With::Nothing) => Hotkey::ChatLog,
        (0x3b, With::Nothing) => Hotkey::Editor,
        (0x3c, With::Nothing) => Hotkey::ZoomMode,
        (0x3d, With::Nothing) => Hotkey::Pause,
        (0x57, With::Nothing) => Hotkey::Clock,
        (0x3f, With::Nothing) => Hotkey::SeeThrough,
        (0x30 | 0x1e | 0x21 | 0x20, With::Nothing | With::Shift) => {
            let kind = [0x30, 0x1e, 0x21, 0x20].iter().position(|c| *c == code)?;
            Hotkey::Aircraft { kind: u8::try_from(kind).ok()?, add: with == With::Shift }
        }
        (_, With::Control) => {
            let (_, object) = BUILDINGS.iter().find(|(c, _)| *c == code)?;
            Hotkey::Cycle { objects: [*object, -1], add: false }
        }
        (0x2c, With::ControlAlt) => Hotkey::AttackPlayers { defend: false },
        (0x2c, With::ControlShift) => Hotkey::AttackPlayers { defend: true },
        (0x21, With::Alt) => Hotkey::Flare,
        (_, With::Alt) if DIGITS.contains(&code) => Hotkey::CentreGroup(code - DIGITS.start()),
        (_, With::Alt) => Hotkey::Stance(STANCES.iter().find(|(c, _)| *c == code)?.1),
        _ => return None,
    };
    assert!(!matches!(found, Hotkey::CentreGroup(g) if g > 9), "a group from 0 to 9");
    let cycles = matches!(found, Hotkey::Cycle { .. } | Hotkey::SaveOrLoad(_));
    assert!(with != With::Control || cycles, "Control cycles, or loads with F4");
    assert!(!matches!(found, Hotkey::Stance(s) if s != 5 && s > 2), "one of the four stances");
    Some(found)
}

/// Where `hot` stands in the order the main game form added its keys (`AddHotKey` calls of
/// 0064c8b0, in the order they run: the ten digits' four bindings first, then the rest), and
/// whether its binding carries the flag at `+0x35` that lets it fire beside another key
/// (`UIForm::AddHotKey`'s tenth argument: Page Up here, with the arrows, Shift alone, the
/// brackets and the backquote the port does not bind through this list).
fn order(hot: Hotkey) -> (u8, bool) {
    // The digits take ranks 0 to 39, the later calls 40 and up, as `n + 34` for the call `n`.
    let call = |n: u8| n + 34;
    let ranked = match hot {
        Hotkey::CentreGroup(digit) => 4 * digit + 3,
        Hotkey::Stance(stance) => call(6 + [0, 1, 2, 0, 0, 3][usize::from(stance.min(5))]),
        Hotkey::Aircraft { kind, add } => call(if add { 15 } else { 10 } + kind),
        Hotkey::ChatLog => call(14),
        Hotkey::Speed { faster } | Hotkey::Seek { forward: faster } => {
            call(if faster { 26 } else { 27 })
        }
        Hotkey::Chat => call(29),
        Hotkey::IdleMilitary { add } => call(33 + u8::from(add)),
        Hotkey::Follow => call(36),
        Hotkey::Flare => call(41),
        Hotkey::AttackPlayers { defend } => call(53 + u8::from(defend)),
        Hotkey::Cycle { objects: [object, -1], .. } => {
            let at = BUILDINGS.iter().position(|(_, o)| *o == object).unwrap_or(0);
            call(BUILDING_ORDER[at])
        }
        Hotkey::Cycle { .. } => call(44),
        Hotkey::IdleCitizen { add } => call(55 + u8::from(add)),
        Hotkey::NextEvent => call(57),
        Hotkey::Editor => call(58),
        Hotkey::ZoomMode => call(59),
        Hotkey::Pause => call(60),
        Hotkey::SeeThrough => call(64),
        Hotkey::Options => call(65),
        Hotkey::Clock => call(66),
        Hotkey::Delete { all } => call(24 + u8::from(all)),
        Hotkey::SaveOrLoad(key) => call(61 + key as u8),
    };
    (ranked, hot == Hotkey::ChatLog)
}

/// The keys of one frame that fire, as `UIForm::UpdateKeyboard` (lle 1007280c) lets them: it
/// walks the form's keys from the last added to the first, and once a key without the `+0x35`
/// flag has fired, no other key without it is tried that frame; keys with the flag fire
/// regardless. The survivors come out in that walk's order.
pub fn one_a_frame(found: &[Hotkey]) -> Vec<Hotkey> {
    let mut ranked: Vec<(u8, bool, Hotkey)> =
        found.iter().map(|hot| (order(*hot).0, order(*hot).1, *hot)).collect();
    ranked.sort_by_key(|(rank, _, _)| core::cmp::Reverse(*rank));
    let mut fired = false;
    let mut kept = Vec::new();
    for (_, flagged, hot) in ranked {
        if fired && !flagged {
            continue;
        }
        fired |= !flagged;
        kept.push(hot);
    }
    assert!(kept.len() <= found.len(), "only drops keys");
    assert!(kept.iter().filter(|h| !order(**h).1).count() <= 1, "one plain key a frame");
    kept
}

/// Delete's scan code (DirectInput's `DIK_DELETE`).
const DELETE_CODE: u8 = 0xd3;

/// The hot keys a frame's `events` press, following the modifiers in `held` across frames. A
/// binding fires as its key goes down, except Options, which fires as F10 comes up (it is the
/// binding's just-unpressed event).
pub fn pressed(events: &[platform::Event], held: &mut Modifiers) -> Vec<Hotkey> {
    use platform::{Event, KEY_ALT, KEY_CONTROL, KEY_SHIFT};
    let mut found = Vec::new();
    for event in events {
        match *event {
            Event::KeyDown(KEY_SHIFT) => held.shift = true,
            Event::KeyUp(KEY_SHIFT) => held.shift = false,
            Event::KeyDown(KEY_CONTROL) => held.control = true,
            Event::KeyUp(KEY_CONTROL) => held.control = false,
            Event::KeyDown(KEY_ALT) => held.alt = true,
            Event::KeyUp(KEY_ALT) => held.alt = false,
            // The port's addition: a Mac keyboard's "delete" key is Backspace, and a laptop has
            // no forward Delete without Fn, so it deletes units there too.
            Event::KeyDown(platform::KEY_BACKSPACE) if cfg!(target_os = "macos") => {
                found.extend(find(DELETE_CODE, *held));
            }
            Event::KeyDown(key) => {
                let hot = platform::scan_code(key).and_then(|c| find(c, *held));
                found.extend(hot.filter(|h| *h != Hotkey::Options));
            }
            // The port's addition: macOS keeps F11 for Show Desktop while that shortcut is on
            // (its default), so the key never reaches the game; Command-T steps the clock too.
            Event::Shortcut(platform::KEY_T) => found.push(Hotkey::Clock),
            Event::KeyUp(key) => {
                let hot = platform::scan_code(key).and_then(|c| find(c, *held));
                found.extend(hot.filter(|h| *h == Hotkey::Options));
            }
            _ => {}
        }
    }
    assert!(found.len() <= events.len(), "a hot key per event at most");
    let found = one_a_frame(&found);
    let released = events.iter().any(|e| matches!(e, Event::KeyUp(_)));
    assert!(released || !found.contains(&Hotkey::Options), "the options as a key comes up");
    found
}

/// The letters' scan codes, by row from the row's first code (`UIHotKey::sHotKey`, whose records
/// are DirectInput's codes for `dbuihotkey`'s letters).
const LETTER_ROWS: [(u8, &str); 3] = [(0x10, "qwertyuiop"), (0x1e, "asdfghjkl"), (0x2c, "zxcvbnm")];

/// The letter whose key goes down (true) or comes up in `event`, by its place on a US keyboard.
/// The command panel's squares take it from here and not from the typed text, which repeats
/// while a key is held (`UIHotKey::SetJustPressedEvent` and `SetJustUnpressedEvent`,
/// `RebuildCommandButtons_00651a19`).
pub fn letter_key(event: &platform::Event) -> Option<(char, bool)> {
    let (key, down) = match *event {
        platform::Event::KeyDown(key) => (key, true),
        platform::Event::KeyUp(key) => (key, false),
        _ => return None,
    };
    let code = platform::scan_code(key)?;
    let found = LETTER_ROWS
        .iter()
        .find_map(|(first, row)| row.chars().nth(usize::from(code.checked_sub(*first)?)));
    assert!(found.is_none_or(|c| c.is_ascii_lowercase()), "a letter");
    assert!(found.is_none() || (0x10..=0x32).contains(&code), "in the letters' rows");
    found.map(|letter| (letter, down))
}

/// The letter whose key goes down in `event`.
pub fn letter(event: &platform::Event) -> Option<char> {
    letter_key(event).filter(|(_, down)| *down).map(|(letter, _)| letter)
}

/// Whether the attack-player key sends its message (`EEUIEMGAttackPlayer::ProcessEvent`
/// 0064a0b9): not with the communications object's `+0x2e` set, which a replay does, and a game
/// more than one person plays (`EEMStartLoading::Execute` 004bee57).
pub fn attack_key_sends(replay: bool, multiplayer: bool) -> bool {
    !replay && !multiplayer
}

#[cfg(test)]
mod tests {
    use super::{Hotkey, Modifiers, find};

    const NONE: Modifiers = Modifiers { shift: false, control: false, alt: false };
    const SHIFT: Modifiers = Modifiers { shift: true, control: false, alt: false };
    const CONTROL: Modifiers = Modifiers { shift: false, control: true, alt: false };
    const ALT: Modifiers = Modifiers { shift: false, control: false, alt: true };

    /// On a Mac the key marked "delete" (Backspace) is the Delete key, with and without Shift;
    /// elsewhere it is bound to nothing.
    #[test]
    fn a_macs_delete_key_deletes() {
        use platform::{Event, KEY_BACKSPACE, KEY_SHIFT};
        let press = |events: &[Event]| super::pressed(events, &mut Modifiers::default());
        let want = |all| match cfg!(target_os = "macos") {
            true => vec![Hotkey::Delete { all }],
            false => Vec::new(),
        };
        assert_eq!(press(&[Event::KeyDown(KEY_BACKSPACE)]), want(false));
        let shifted = [Event::KeyDown(KEY_SHIFT), Event::KeyDown(KEY_BACKSPACE)];
        assert_eq!(press(&shifted), want(true));
    }

    /// The bindings map as the main game form makes them: Tab and comma the idle units (Shift
    /// adds), H the town, Control with a letter a building type, the keypad's + and − the
    /// speed, Return the chat, F10 the options, Alt with a letter a stance and with a digit a
    /// group; two modifiers together match nothing, and unbound keys nothing.
    #[test]
    fn the_hot_keys_map_to_their_actions() {
        // Every letter has one key, and a held key's repeat is none.
        use platform::{Event, Key};
        for wanted in 'a'..='z' {
            let of = |k: &Key| super::letter(&Event::KeyDown(*k)) == Some(wanted);
            let keys: Vec<Key> = (0..=Key::MAX).filter(of).collect();
            assert_eq!(keys.len(), 1, "{wanted}");
            assert_eq!(super::letter(&Event::KeyRepeat(keys[0])), None, "{wanted} held");
        }
        assert_eq!(find(0x0f, NONE), Some(Hotkey::IdleCitizen { add: false }));
        assert_eq!(find(0x0f, SHIFT), Some(Hotkey::IdleCitizen { add: true }));
        assert_eq!(find(0x33, NONE), Some(Hotkey::IdleMilitary { add: false }));
        assert_eq!(find(0x23, NONE), Some(Hotkey::Cycle { objects: [35, 41], add: false }));
        assert_eq!(find(0x30, CONTROL), Some(Hotkey::Cycle { objects: [34, -1], add: false }));
        assert_eq!(find(0x2d, CONTROL), Some(Hotkey::Cycle { objects: [586, -1], add: false }));
        assert_eq!(find(0x4e, NONE), Some(Hotkey::Speed { faster: true }));
        assert_eq!(find(0x4a, NONE), Some(Hotkey::Speed { faster: false }));
        assert_eq!(find(0x0d, NONE), Some(Hotkey::Speed { faster: true }), "the main row's =");
        assert_eq!(find(0x0c, NONE), Some(Hotkey::Speed { faster: false }), "and its −");
        assert_eq!(find(0x1c, NONE), Some(Hotkey::Chat));
        assert_eq!(find(0x9c, NONE), Some(Hotkey::Chat), "the keypad's Enter too");
        assert_eq!(find(0x44, NONE), Some(Hotkey::Options));
        assert_eq!(find(0x1f, ALT), Some(Hotkey::Stance(0)));
        assert_eq!(find(0x1e, ALT), Some(Hotkey::Stance(5)));
        assert_eq!(find(0x02, ALT), Some(Hotkey::CentreGroup(0)));
        assert_eq!(find(0x0b, ALT), Some(Hotkey::CentreGroup(9)), "0 is the tenth group");
        assert_eq!(find(0x23, SHIFT), None, "Shift+H is not bound");
        assert_eq!(find(0x12, CONTROL), None, "Control+E is not bound");
        let both = Modifiers { shift: true, control: true, alt: false };
        assert_eq!(find(0x0f, both), None, "two modifiers match nothing");
        assert_eq!(find(0x02, NONE), None, "a bare digit is the saved groups'");
    }

    /// Page Up, F2, F3 and F11 bare, as the main game form binds them (0064c8b0 with scan codes
    /// 0xc9, 0x3c, 0x3d and 0x57 and no modifier): the chat log, the zoom mode, the pause and
    /// the clock's mode; and B, A, F and D bare or with Shift, the airplanes of kinds 0 to 3.
    #[test]
    fn page_up_f3_and_f11() {
        assert_eq!(find(0xc9, NONE), Some(Hotkey::ChatLog));
        assert_eq!(find(0x3d, NONE), Some(Hotkey::Pause));
        assert_eq!(find(0x3c, NONE), Some(Hotkey::ZoomMode), "and F2 the zoom mode");
        assert_eq!(find(0x3b, NONE), Some(Hotkey::Editor), "and F1 the editor");
        assert_eq!(find(0x3b, SHIFT), None, "bound bare only");
        assert_eq!(find(0x21, ALT), Some(Hotkey::Flare), "and Alt+F the flare");
        assert_eq!(find(0x57, NONE), Some(Hotkey::Clock));
        assert_eq!(find(0x57, SHIFT), None, "bound bare only");
        assert_eq!(find(0x3d, CONTROL), None, "bound bare only");
        assert_eq!(find(0x30, NONE), Some(Hotkey::Aircraft { kind: 0, add: false }), "B");
        assert_eq!(find(0x20, SHIFT), Some(Hotkey::Aircraft { kind: 3, add: true }), "Shift+D");
        assert_eq!(find(0x1e, NONE), Some(Hotkey::Aircraft { kind: 1, add: false }), "A");
        assert_eq!(find(0x21, NONE), Some(Hotkey::Aircraft { kind: 2, add: false }), "F");
    }

    /// Command-T steps the clock as F11 does (the port's addition, for a Mac whose F11 is Show
    /// Desktop); a bare T and Command with another key do not.
    #[test]
    fn command_t_steps_the_clock() {
        use platform::Event::{KeyDown, Shortcut};
        let pressed = |event| super::pressed(&[event], &mut Modifiers::default());
        assert_eq!(pressed(Shortcut(platform::KEY_T)), [Hotkey::Clock]);
        assert!(!pressed(KeyDown(platform::KEY_T)).contains(&Hotkey::Clock), "bare T is not it");
        assert!(pressed(Shortcut(platform::KEY_L)).is_empty(), "the window's own shortcut");
    }

    /// Delete bare and with Shift, and F4 bare, with Shift and with Control, as 0064c8b0 binds
    /// them; any other modifier matches nothing.
    #[test]
    fn delete_and_f4() {
        use crate::quick_save::Key;
        assert_eq!(find(0xd3, NONE), Some(Hotkey::Delete { all: false }), "the leader");
        assert_eq!(find(0xd3, SHIFT), Some(Hotkey::Delete { all: true }), "every one");
        assert_eq!(find(0xd3, CONTROL), None, "Control+Delete is not bound");
        assert_eq!(find(0x3e, NONE), Some(Hotkey::SaveOrLoad(Key::Save)));
        assert_eq!(find(0x3e, SHIFT), Some(Hotkey::SaveOrLoad(Key::LoadQuick)));
        assert_eq!(find(0x3e, CONTROL), Some(Hotkey::SaveOrLoad(Key::LoadAuto)));
        assert_eq!(find(0x3e, ALT), None);
    }

    /// Z with Control and Alt, or Control and Shift, is the attack-player key; with any other
    /// pair, or one modifier, or none, it is nothing.
    #[test]
    fn control_z_attacks_players() {
        let control_alt = Modifiers { shift: false, control: true, alt: true };
        let control_shift = Modifiers { shift: true, control: true, alt: false };
        let shift_alt = Modifiers { shift: true, control: false, alt: true };
        assert_eq!(find(0x2c, control_alt), Some(Hotkey::AttackPlayers { defend: false }));
        assert_eq!(find(0x2c, control_shift), Some(Hotkey::AttackPlayers { defend: true }));
        assert_eq!(find(0x2c, shift_alt), None);
        assert_eq!(find(0x2c, CONTROL), None, "Control+Z alone is not bound");
        assert_eq!(find(0x2c, NONE), None);
        assert_eq!(find(0x30, control_alt), None, "only Z");
    }

    /// Two keys pressed in one frame: the form's walk tries the key added last first, and once
    /// a key without the flag has fired the others without it are passed over; Page Up, which
    /// carries the flag, fires beside any. Tab (added 55th) beats the period (36th); Page Up
    /// stays with whichever fired.
    #[test]
    fn one_plain_key_fires_a_frame() {
        let tab = Hotkey::IdleCitizen { add: false };
        assert_eq!(super::one_a_frame(&[Hotkey::Follow, tab]), [tab], "the later key wins");
        assert_eq!(super::one_a_frame(&[tab, Hotkey::Follow]), [tab], "whatever the order");
        assert_eq!(
            super::one_a_frame(&[Hotkey::ChatLog, Hotkey::Follow]),
            [Hotkey::Follow, Hotkey::ChatLog],
            "the flagged key beside it, after the later-added one"
        );
        assert_eq!(super::one_a_frame(&[Hotkey::ChatLog, tab]), [tab, Hotkey::ChatLog]);
        assert_eq!(super::one_a_frame(&[]), []);
        assert_eq!(super::one_a_frame(&[Hotkey::Clock, Hotkey::Pause]), [Hotkey::Clock]);
    }

    /// Events press hot keys as keys go down, F10 as it comes up, and the modifiers follow
    /// their keys across calls.
    #[test]
    fn events_press_hot_keys() {
        use platform::Event;
        let mut held = Modifiers::default();
        let tab = [Event::KeyDown(platform::KEY_TAB)];
        assert_eq!(super::pressed(&tab, &mut held), [Hotkey::IdleCitizen { add: false }]);
        let shift_tab = [Event::KeyDown(platform::KEY_SHIFT), Event::KeyDown(platform::KEY_TAB)];
        assert_eq!(super::pressed(&shift_tab, &mut held), [Hotkey::IdleCitizen { add: true }]);
        assert!(held.shift, "Shift stays held");
        super::pressed(&[Event::KeyUp(platform::KEY_SHIFT)], &mut held);
        // F10 by the system's own key code: `kVK_F10` on a Mac, `VK_F10` elsewhere.
        let f10 = if cfg!(target_os = "macos") { 0x6d } else { 0x79 };
        assert!(super::pressed(&[Event::KeyDown(f10)], &mut held).is_empty(), "not yet");
        assert_eq!(super::pressed(&[Event::KeyUp(f10)], &mut held), [Hotkey::Options]);
        let alt_one = [Event::KeyDown(platform::KEY_ALT), Event::KeyDown(platform::KEY_DIGITS[0])];
        assert_eq!(super::pressed(&alt_one, &mut held), [Hotkey::CentreGroup(0)]);
    }

    /// The attack-player key works only for a person playing alone.
    #[test]
    fn the_attack_key_is_for_one_person() {
        assert!(super::attack_key_sends(false, false), "alone");
        assert!(!super::attack_key_sends(false, true), "with others");
        assert!(!super::attack_key_sends(true, false), "in a replay");
    }
}
