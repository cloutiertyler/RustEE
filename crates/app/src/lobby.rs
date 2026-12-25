//! The random-map setup screen drawn and driven (form 26, the "Multi/Single Setup
//! Screen(Lobby)"; `notes/interface.md` 8): each slot's player, team and colour, the game's
//! options in their drop-downs, victory's check box, and Start, over the state of
//! `crate::setup`. The form's backgrounds, labels and Cancel button are `crate::hud`'s.
//!
//! The port shows the screen for a game alone. The original shows it over the network too, from
//! the multiplayer form (30) its main menu never opens (`notes/interface.md` 8.1): LAN games go
//! through the WON lobby's room instead (`crate::won`).

use crate::lobby_messages::Check;
use crate::setup::{Choice, FORM_SLOTS as SLOTS, Kind, Problem, Settings, Setup};
use std::collections::BTreeMap;
use view::interface::Canvas;
use view::layout::{Layout, Rectangle};

mod dropdowns;

/// The setup form, the single-player menu's Play Random Map button that opens it, and its Start
/// and Cancel buttons, by `dbuicontrols` position.
pub const SETUP_FORM: i32 = 26;
pub const PLAY_RANDOM_MAP: u32 = 360;
pub const START: u32 = 2511;
pub const CANCEL: u32 = 2512;
/// Slot 1's player combo, team combo, colour button and ping indicator; slot `n`'s follow at
/// `n − 1` past them.
const KIND_COMBOS: u32 = 2531;
const SLOT_COUNT: u32 = 8;
const _: () = assert!(SLOT_COUNT as usize == SLOTS, "a row of controls a slot");
const TEAM_COMBOS: u32 = 2563;
const COLOUR_BUTTONS: u32 = 2579;
/// The game options' drop-downs.
const OPTIONS: [(u32, Choice); 10] = [
    (2682, Choice::MapType),
    (2680, Choice::MapSize),
    (2684, Choice::Resources),
    (2686, Choice::EpochStart),
    (2601, Choice::EpochEnd),
    (2688, Choice::Population),
    (2690, Choice::Wonders),
    (2706, Choice::Variant),
    (2708, Choice::Difficulty),
    (2710, Choice::Speed),
];
/// The Game Type combo, slot 1's citizen bonus combo (`+ slot` for the rest), and the Record
/// Games check box.
const GAME_TYPE_COMBO: u32 = 2678;
const CITIZEN_COMBOS: u32 = 2629;
const RECORD_BOX: u32 = 2715;
/// The labels a person sees in place of controls they may not change: the options' ("... Label2",
/// in [`OPTIONS`]' order), the Game Type's, and each slot's name, team, colour and citizens.
const OPTION_LABELS: [u32; 10] = [2697, 2696, 2698, 2699, 2700, 2701, 2702, 2722, 2723, 2724];
const GAME_TYPE_LABEL: u32 = 2695;
const NAME_LABELS: u32 = 2547;
/// Their positions skip the ending epoch's combo, 2601.
const TEAM_LABELS: [u32; SLOTS] = [2595, 2596, 2597, 2598, 2599, 2600, 2602, 2603];
/// The ending epoch's label, which the data leaves showing with no text.
pub const EPOCH_END_LABEL: u32 = 2700;
const COLOUR_LABELS: u32 = 2613;
const CITIZEN_LABELS: u32 = 2645;
/// "Ready" and "PING" over their columns, which a game alone hides
/// (`EEUIELEActivateSinglePlayer::ProcessEvent` 005cecd9).
const READY_LABEL: u32 = 2502;
const PING_LABEL: u32 = 2507;
/// Map Size's and Map Type's captions, hidden with their controls for a scenario or a saved
/// game (`SetLobbyControlsFromOptions_005cd0f3`).
const MAP_LABELS: [u32; 2] = [2679, 2681];
/// The two full-screen pictures (`dbuiback` 162 "Single Setup Screen BG" and 137 "Multi Setup
/// Screen BG"): opening the form shows one and hides the other (005cecd9, 005ce4bd, 005ceb65).
pub const BACKGROUND_GROUPS: [u8; 2] = [5, 6];

/// The group form `form`'s background `id` shows with, for the setup screen's two pictures.
pub fn background_group(form: i32, id: i32) -> Option<u8> {
    let group = match (form, id) {
        (SETUP_FORM, 162) => Some(BACKGROUND_GROUPS[0]),
        (SETUP_FORM, 137) => Some(BACKGROUND_GROUPS[1]),
        _ => None,
    };
    assert!(group.is_none() || form == SETUP_FORM, "the setup screen's alone");
    assert!(BACKGROUND_GROUPS[0] != BACKGROUND_GROUPS[1], "one or the other");
    group
}
/// The Game Type combo's entries, as the table at `DAT_008afd6c` lists them (read from the
/// user's `Empire Earth.exe`): Random Map, Saved Game and Scenario.
const GAME_TYPE_NAMES: [u32; 3] = [0x7a1a, 0x7a1c, 0x7a1b];
/// "Victory Allowed".
const VICTORY_BOX: u32 = 2721;
/// A closed drop-down's height as a fraction of the screen's: the row of the label the game
/// shows in its place when it may not be changed ("... Label2", the same top) **[likely]**.
const COMBO_ROW: f32 = 0.024_772;
/// The strings the slots and options show (`FUN_005cc757`, `FUN_005cd0f3`): the person when
/// unnamed, a computer player, an open slot; the first map size and epoch; no wonders.
pub const HUMAN: u32 = 0x5048;
pub const COMPUTER: u32 = 0x7621;
const _: () = assert!(GAME_TYPE_NAMES.len() == 3, "the lobby's words");
const OPEN: u32 = 0x7620;
const CLOSED: u32 = 0x7622;
const SIZE_NAMES: u32 = 0x7404;
/// The game speeds' names, by the option's value (the table at `DAT_008afd5c` that
/// `FUN_005cd0f3` reads, from the user's `Empire Earth.exe`).
const SPEED_NAMES: [u32; crate::setup::SPEEDS as usize] = [0x77c0, 0x7a16, 0x77c1, 0x7be1];
/// The difficulties' names (`DAT_008afd3c`): Easy, Medium and Hard.
const DIFFICULTY_NAMES: [u32; crate::setup::DIFFICULTIES as usize] = [0x763d, 0x7628, 0x763e];
const EPOCH_NAMES: u32 = 0x75c1;
const OFF: u32 = 0x7648;

/// A control the lobby draws: its layout, border, text size and colour.
#[derive(Clone, Copy, Debug)]
struct Control {
    layout: Layout,
    border: u32,
    size: f32,
    colour: u32,
}

/// The words the lobby shows, from the language DLL and the user's databases.
#[derive(Clone, Debug, Default)]
struct Words {
    kinds: [String; 4],
    /// The person's name, when they gave one.
    person: Option<String>,
    difficulties: Vec<String>,
    sizes: Vec<String>,
    epochs: Vec<String>,
    resources: Vec<String>,
    variants: BTreeMap<u8, String>,
    map_types: Vec<String>,
    speeds: Vec<String>,
    off: String,
    game_types: Vec<String>,
}

/// The setup screen's state and controls.
#[derive(Debug)]
pub struct Lobby {
    pub setup: Setup,
    /// Where the game options are remembered (`crate::game_options`), what the file held and
    /// the map types' names, so that Start can save the next game's.
    remembering: Option<(std::path::PathBuf, crate::game_options::Remembered, Vec<String>)>,
    controls: BTreeMap<u32, Control>,
    words: Words,
    /// The player colours (`dbcolortable`), `0x00RRGGBB`.
    colours: Vec<u32>,
    /// Why Start last refused, until something changes.
    pub problem: Option<Problem>,
    /// The refusals Start has just shown, each a message box (`crate::message_box`), until
    /// the menus take them.
    pub refusals: Vec<Problem>,
}

/// String `id` of the language DLL, empty when missing.
fn string(dll: Option<&[u8]>, id: u32) -> String {
    let mut text = [0u16; 256];
    let found = dll.and_then(|d| db::strings::string(d, id, &mut text).ok());
    let made = found.map_or_else(String::new, |n| String::from_utf16_lossy(&text[..n]));
    assert!(made.len() < 1024, "a short string");
    assert!(dll.is_some() || made.is_empty(), "words from the DLL");
    assert!(!made.contains('\0') || made.is_empty() || dll.is_some(), "text, not padding");
    made
}

impl Lobby {
    /// The lobby from the user's files under `root`, a fresh setup drawn from `seed`; `None`
    /// without the data a random map needs.
    pub fn load(root: &std::path::Path, seed: u32) -> Option<Lobby> {
        let choices = crate::skirmish::choices(root).ok()?;
        if choices.map_types == 0 || choices.resources == 0 {
            return None;
        }
        let controls = controls(root).ok()?;
        let colours = crate::skirmish::colour_table(root).ok()?;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 255")]
        let channel = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        let pack = |c: [f32; 3]| channel(c[0]) << 16 | channel(c[1]) << 8 | channel(c[2]);
        let map_types = crate::skirmish::map_types(root);
        let remembered =
            crate::game_options::Remembered::load(&root.join(crate::game_options::PATH));
        let words = words(root, &choices);
        let mut setup = Setup::new(choices, seed);
        // The lobby opens with the last game's options (`LoadRegistryGameOptions_0052a19a`).
        remembered.apply(&mut setup, &map_types);
        let lobby = Lobby {
            words,
            remembering: Some((root.join(crate::game_options::PATH), remembered, map_types)),
            setup,
            controls,
            colours: colours.into_iter().map(pack).collect(),
            problem: None,
            refusals: Vec::new(),
        };
        assert!(lobby.controls.contains_key(&START), "a Start button");
        assert!(lobby.colours.iter().all(|c| c >> 24 == 0), "plain colours");
        assert!(lobby.setup.check().is_ok(), "a fresh setup can start");
        Some(lobby)
    }

    /// Names the person for their slot as the setup opens (`EEUIESPERandomMap::ProcessEvent`
    /// 005d817a); an empty `name` leaves string 0x5048, "Human", as the original does.
    pub fn name_person(&mut self, name: &str) {
        assert!(!name.contains('\n'), "one line");
        assert_eq!(self.words.kinds.len(), 4, "a person's word first");
        self.setup.settings.extras.unnamed = name.is_empty();
        self.words.person = (!name.is_empty()).then(|| name.to_owned());
    }

    /// Whether the game described has a person without a name, after its own encoding.
    #[cfg(test)]
    pub fn unnamed(&self) -> bool {
        let described = self.setup.settings.encode();
        let settings = Settings::parse(&described).expect("its own words");
        assert_eq!(settings, self.setup.settings, "read back as written");
        settings.extras.unnamed
    }

    /// Where control `position` sits on a `width × height` screen; a drop-down closed.
    fn place(&self, position: u32, (width, height): (u32, u32)) -> Option<Rectangle> {
        let control = self.controls.get(&position)?;
        #[allow(clippy::cast_precision_loss, reason = "small frames")]
        let screen = Rectangle { left: 0.0, top: 0.0, right: width as f32, bottom: height as f32 };
        let mut place = control.layout.pixels(&screen, false);
        let combo = OPTIONS.iter().any(|(p, _)| *p == position)
            || position == GAME_TYPE_COMBO
            || (CITIZEN_COMBOS..CITIZEN_COMBOS + SLOT_COUNT).contains(&position)
            || (KIND_COMBOS..KIND_COMBOS + SLOT_COUNT).contains(&position)
            || (TEAM_COMBOS..TEAM_COMBOS + SLOT_COUNT).contains(&position);
        if combo {
            place.bottom = place.top + COMBO_ROW * screen.bottom;
        }
        assert!(place.right >= place.left, "a control with a width");
        assert!(!combo || place.bottom > place.top, "a closed drop-down has a row");
        assert!(self.controls.contains_key(&position), "a control of the lobby");
        Some(place)
    }

    /// Acts on the left and right clicks in `events`: a slot's player combo cycles its player, its
    /// team combo and colour button step forward on the left button and back on the right
    /// (`EEUIELEIncChangeColor`, `EEUIELEDecChangeColor`), its ping indicator picks its
    /// civilization; the options' drop-downs step their values; the check box allows victory;
    /// Start returns the settings when its checks pass, else notes why not. The original drops
    /// a list from each combo; the port steps through it instead.
    pub fn click(&mut self, events: &[platform::Event], size: (u32, u32)) -> Option<Settings> {
        let mut started = None;
        for event in events {
            let platform::Event::MouseUp { button, x, y } = *event else { continue };
            let forward = match button {
                platform::Button::Left => true,
                platform::Button::Right => false,
                platform::Button::Middle => continue,
            };
            #[allow(clippy::cast_precision_loss, reason = "pixels")]
            let point = (x as f32 + 0.5, y as f32 + 0.5);
            let Some(position) = self.hit(point, size) else { continue };
            if position == START && forward {
                match self.setup.check() {
                    Ok(()) => {
                        started = Some(self.setup.settings.clone());
                        self.remember();
                    }
                    Err(problem) => {
                        self.problem = Some(problem);
                        self.refusals = self.setup.refusals();
                    }
                }
                continue;
            }
            self.problem = None;
            self.act(position, forward);
        }
        assert!(started.is_none() || self.problem.is_none(), "a start is no refusal");
        assert!(
            started
                .as_ref()
                .is_none_or(|s| self.setup.check().is_ok() && *s == self.setup.settings)
        );
        assert!(started.as_ref().is_none_or(|s| s.slots[0].kind.person()), "a person's");
        started
    }

    /// Saves the game options Start is about to play (`SaveRegistryGameOptions_0052b80c`), as
    /// the next lobby's. Nothing is written by a test, which would change the user's.
    fn remember(&mut self) {
        let Some((path, kept, map_types)) = self.remembering.as_mut() else { return };
        *kept = kept.with(&self.setup, map_types);
        if !cfg!(test) {
            let _ = kept.save(path);
        }
        assert!(kept.numbers.len() == crate::game_options::NUMBERS.len(), "a value each");
    }

    /// Whether the options, the computer players' teams and the citizens show their controls:
    /// for a random map (`SetLobbyControlsFromOptions_005cd0f3`, `FillLobbyPlayerRow_005cc14a`);
    /// else their labels show.
    pub(super) fn changeable(&self) -> bool {
        let changeable = self.setup.settings.extras.game_type == 0;
        assert!(self.setup.settings.extras.game_type < crate::setup::GAME_TYPES, "a type");
        changeable
    }

    /// Whether slot `slot`'s player opens its list: every slot's but the person's own
    /// (`LobbyShowName_005ccca7`).
    pub(super) fn kind_changeable(&self, slot: usize) -> bool {
        let kind = self.setup.settings.slots[slot].kind;
        let changeable = slot != 0 && self.changeable() && kind != Kind::Human;
        assert!(!changeable || slot < SLOTS, "a slot of the form");
        changeable
    }

    /// Whether slot `slot`'s team opens its list: every player's, for a random map
    /// (`FillLobbyPlayerRow_005cc14a` part 3).
    pub(super) fn team_changeable(&self, slot: usize) -> bool {
        let settings = &self.setup.settings;
        let changeable = settings.slots[slot].kind.plays() && settings.extras.game_type == 0;
        assert!(!changeable || settings.slots[slot].kind != Kind::Open, "a player's");
        changeable
    }

    /// Whether slot `slot`'s colour steps: a person's own alone (`FillLobbyPlayerRow_005cc14a`
    /// part 2 shows the button for a local block of type 1; a computer player shows no colour
    /// at all) **[sure]**.
    fn colour_changeable(&self, slot: usize) -> bool {
        let human = self.setup.settings.slots[slot].kind == Kind::Human;
        let changeable = human && self.team_changeable(slot);
        assert!(!changeable || human, "a person's");
        changeable
    }

    /// Dresses the form for this lobby, before it is drawn: the picture and the labels a game
    /// alone shows, the option boxes' states, and the controls the game hides. Record Games and
    /// Victory Allowed are hidden for everyone (`SetLobbyControlsFromOptions_005cd0f3` hides
    /// both, their bitmaps and their labels), so victory stays as the remembered options have
    /// it: allowed **[sure]**. Every option box shows alone, the cheat codes' too (005ce4bd and
    /// 005ceb65 hide that one only over the network) **[sure]**.
    pub fn dress(&self, form: &crate::hud::Hud) {
        form.open_group(BACKGROUND_GROUPS[0]);
        let mut hidden = vec![READY_LABEL, PING_LABEL];
        if self.setup.settings.extras.game_type != 0 {
            hidden.extend(MAP_LABELS);
        }
        form.hide_captions(&hidden);
        for control in [VICTORY_BOX, RECORD_BOX] {
            form.widgets.set_hidden(control, true);
        }
        for check in Check::ALL {
            form.widgets.set_hidden(check.control(), false);
            let state = self.setup.settings.extras.checks[check.index()];
            form.widgets.set_checked(check.control(), state);
        }
        assert!(hidden.len() <= 4, "a few labels");
        assert!(!hidden.contains(&START), "Start shows alone");
    }

    /// The control under `point`, among those the lobby drives; a slot's own controls only while
    /// someone plays it.
    fn hit(&self, (x, y): (f32, f32), size: (u32, u32)) -> Option<u32> {
        let inside = |p: u32| {
            self.place(p, size)
                .is_some_and(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
        };
        let mut candidates: Vec<u32> = vec![START];
        if self.changeable() {
            candidates.extend(Check::ALL.iter().map(|c| c.control()));
            candidates.extend(OPTIONS.iter().map(|(p, _)| *p));
        }
        for (slot, settings) in (0..SLOT_COUNT).zip(self.setup.settings.slots) {
            let index = slot as usize;
            if self.kind_changeable(index) {
                candidates.push(KIND_COMBOS + slot);
            }
            if self.team_changeable(index) {
                candidates.push(TEAM_COMBOS + slot);
            }
            if self.colour_changeable(index) {
                candidates.push(COLOUR_BUTTONS + slot);
            }
            if self.changeable() && settings.kind.plays() {
                candidates.push(CITIZEN_COMBOS + slot);
            }
        }
        let found = candidates.into_iter().find(|p| inside(*p));
        assert!(found.is_none_or(|p| self.controls.contains_key(&p)), "a loaded control");
        assert!(size.0 > 0 && size.1 > 0, "a screen");
        assert!(found.is_none_or(|p| p != RECORD_BOX), "the hidden box takes no clicks");
        found
    }

    /// Changes the setup as a click on control `position` does, as far as the person may: a
    /// guest's own seat's change becomes a request to the host instead.
    fn act(&mut self, position: u32, forward: bool) {
        let before = self.setup.settings.clone();
        let slot_of = |first: u32| {
            (first..first + SLOT_COUNT).contains(&position).then(|| (position - first) as usize)
        };
        let seat = [KIND_COMBOS, TEAM_COMBOS, COLOUR_BUTTONS].into_iter().find_map(slot_of);
        assert!(seat.is_none_or(|s| s < SLOTS), "a slot of the form");
        if let Some((_, choice)) = OPTIONS.iter().find(|(p, _)| *p == position) {
            self.setup.cycle(*choice, forward);
        } else if let Some(check) = Check::ALL.into_iter().find(|c| c.control() == position) {
            self.press_check(check, !self.setup.settings.extras.checks[check.index()]);
        } else if let Some(slot) = slot_of(CITIZEN_COMBOS) {
            let count = i64::from(crate::setup::CITIZENS_MAX);
            let now = i64::from(self.setup.settings.extras.citizens[slot]) - 1;
            let next = (now + if forward { 1 } else { count - 1 }).rem_euclid(count);
            self.choose_citizens(slot, i32::try_from(next).expect("an entry"));
        } else if let Some(slot) = slot_of(KIND_COMBOS) {
            self.setup.cycle_kind(slot);
        } else if let Some(slot) = slot_of(TEAM_COMBOS) {
            self.setup.cycle_team(slot, forward);
        } else if let Some(slot) = slot_of(COLOUR_BUTTONS) {
            self.setup.step_colour(slot, forward);
        }
        assert_eq!(self.setup.settings.seed, before.seed, "clicks keep the seed");
        let humans = |s: &Settings| s.slots.iter().filter(|s| s.kind == Kind::Human).count();
        assert_eq!(humans(&self.setup.settings), humans(&before), "clicks seat nobody");
        assert!(self.setup.settings.slots[0].kind.person(), "a person keeps slot 0");
        assert!(self.setup.settings.epoch_end < crate::setup::EPOCHS, "a real ending epoch");
    }

    /// The citizen bonus combo's entry `entry` for `slot` (`EEUIELEChangeCitizenBonus` 005c992b,
    /// `lobby_messages::citizen_bonus`): the message's value becomes the block's count, which
    /// goes to the game with the setup. Whether it changed.
    pub fn choose_citizens(&mut self, slot: usize, entry: i32) -> bool {
        assert!(slot < SLOTS, "a slot of the form");
        if !self.setup.settings.slots[slot].kind.plays() {
            return false;
        }
        let current = u32::from(self.setup.settings.extras.citizens[slot]);
        let Some(message) = crate::lobby_messages::citizen_bonus(
            u8::try_from(slot).expect("a slot"),
            entry,
            current,
        ) else {
            return false;
        };
        assert_eq!(message.kind, crate::lobby_messages::PLAYER_CITIZEN_BONUS, "kind 4");
        self.problem = None;
        self.setup.set_citizens(slot, u8::try_from(message.value).expect("an entry plus one"))
    }

    /// One of the other game option boxes (`lobby_messages::Check`): the same as Record Games,
    /// an option message when the state changed.
    pub fn press_check(&mut self, check: Check, checked: bool) -> bool {
        let kept = self.setup.settings.extras.checks[check.index()];
        let Some((option, value)) = crate::lobby_messages::game_check(check, checked, kept) else {
            return false;
        };
        assert_eq!(option, check.option(), "its own option");
        self.setup.set_check(check, value == 1);
        true
    }

    /// Draws the lobby's own controls over the form `hud` has drawn ([`Lobby::dress`] first):
    /// each slot's row and the options' lists or labels.
    /// chat. The captions, the option boxes, Start and Cancel are the form's own.
    pub fn draw(&self, hud: &crate::hud::Hud, size: (u32, u32), pixels: &mut Canvas<'_>) -> u32 {
        assert_eq!(pixels.len(), (size.0 * size.1) as usize, "a whole frame");
        let mut drawn = 0u32;
        for slot in 0..SLOTS {
            drawn += self.draw_slot(hud, slot, size, pixels);
        }
        drawn += self.draw_labels(hud, size, pixels);
        // Last, so an open list lies over the rest.
        drawn += self.draw_drops(hud, size, pixels);
        assert!(drawn <= 88, "a screen of controls");
        drawn
    }

    /// The options' and the Game Type's labels, where their controls do not show. A scenario
    /// or a saved game shows no map size or type.
    fn draw_labels(&self, hud: &crate::hud::Hud, size: (u32, u32), pixels: &mut Canvas<'_>) -> u32 {
        let mut drawn = 0;
        let game_type = self.setup.settings.extras.game_type;
        // Alone the Game Type shows its label (005cd0f3: the combo asks `DAT_00918c24` 1).
        let name = self.words.game_types.get(game_type_entry(game_type) as usize);
        let text = (GAME_TYPE_LABEL, name.map_or("", String::as_str));
        drawn += u32::from(hud.draw_backed_label(text, None, size, pixels));
        if !self.changeable() {
            for ((_, choice), label) in OPTIONS.iter().zip(OPTION_LABELS) {
                if game_type != 0 && matches!(choice, Choice::MapSize | Choice::MapType) {
                    continue;
                }
                let text = self.option_text(*choice);
                drawn += u32::from(hud.draw_backed_label((label, &text), None, size, pixels));
            }
        }
        assert!(drawn <= 11, "a label a control");
        assert!(drawn > 0 || !hud.combo_known(GAME_TYPE_COMBO), "the Game Type's at least");
        drawn
    }

    /// What slot `slot`'s player reads (`GetLobbyPlayerTypeLabel_005cc757`): a person's name, any
    /// other slot's kind.
    fn slot_name(&self, slot: usize) -> &str {
        let kind = self.setup.settings.slots[slot].kind;
        let word = match kind {
            Kind::Human | Kind::Observer => 0,
            Kind::Computer => 1,
            Kind::Open => 2,
            Kind::Closed => 3,
        };
        assert!(slot < SLOTS, "a slot of the form");
        assert!(word < self.words.kinds.len(), "a word each");
        self.words.person.as_ref().filter(|_| word == 0).unwrap_or(&self.words.kinds[word])
    }

    /// The colour of slot `slot`'s name label (`LobbyShowName_005ccca7`): white, an observer's
    /// green (the yellow and red of a saved game's open seats are a room's).
    fn name_colour(&self, slot: usize) -> u32 {
        const WHITE: u32 = 0x00ff_ffff;
        const GREEN: u32 = 0x0000_ff00;
        let observer = self.setup.settings.slots[slot].kind == Kind::Observer;
        let colour = if observer { GREEN } else { WHITE };
        assert!(slot < SLOT_COUNT as usize, "a slot of the form");
        assert!(colour == WHITE || observer, "green for watching");
        colour
    }

    /// Slot `slot`'s labels, where its lists do not show, and a person's colour
    /// (`FillLobbyPlayerRow_005cc14a`): the button the person steps, or a label of the colour.
    fn draw_slot(
        &self,
        hud: &crate::hud::Hud,
        slot: usize,
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        let settings = self.setup.settings.slots[slot];
        let index = u32::try_from(slot).expect("a few slots");
        let mut drawn = 0;
        if !self.kind_changeable(slot) {
            let name = (NAME_LABELS + index, self.slot_name(slot));
            let colour = Some(self.name_colour(slot));
            drawn += u32::from(hud.draw_backed_label_in(name, (None, colour), size, pixels));
        }
        let mut label = |text: (u32, &str)| {
            drawn += u32::from(hud.draw_backed_label(text, None, size, pixels));
        };
        if !settings.kind.plays() {
            return drawn;
        }
        if !self.team_changeable(slot) {
            let team = if settings.team == 0 { String::new() } else { settings.team.to_string() };
            label((TEAM_LABELS[slot], &team));
        }
        if !self.changeable() {
            let citizens = self.setup.settings.extras.citizens[slot].to_string();
            label((CITIZEN_LABELS + index, &citizens));
        }
        if settings.kind != Kind::Human {
            return drawn;
        }
        let colour = self.colours.get(usize::from(settings.colour)).copied().unwrap_or(0x00ff_ffff);
        if !self.colour_changeable(slot) {
            let label = (COLOUR_LABELS + index, "");
            drawn += u32::from(hud.draw_backed_label(label, Some(colour), size, pixels));
        } else if let Some(place) = self.place(COLOUR_BUTTONS + index, size) {
            let border = self.controls.get(&(COLOUR_BUTTONS + index)).map_or(2, |c| c.border);
            let mut frame = pixels.frame(size.0, size.1);
            view::controls::fill(&mut frame, place, colour);
            crate::hud::bevel(&mut frame, place, border, true);
            drawn += 1;
        }
        assert!(drawn <= 9, "a row's controls");
        assert!(settings.colour < crate::setup::COLOURS, "a colour of the table");
        drawn
    }

    /// What option `choice`'s drop-down shows now.
    fn option_text(&self, choice: Choice) -> String {
        self.option_text_of(&self.setup.settings, choice)
    }

    /// Option `choice`'s text with the settings `s`.
    fn option_text_of(&self, s: &Settings, choice: Choice) -> String {
        let w = &self.words;
        let pick = |list: &[String], at: usize| list.get(at).cloned().unwrap_or_default();
        let text = match choice {
            Choice::MapType => pick(&w.map_types, usize::from(s.map_type)),
            Choice::MapSize => pick(&w.sizes, usize::from(s.map_size)),
            Choice::Resources => pick(&w.resources, usize::from(s.resources)),
            Choice::EpochStart => pick(&w.epochs, usize::from(s.epoch_start)),
            Choice::EpochEnd => pick(&w.epochs, usize::from(s.epoch_end)),
            Choice::Population => s.population_limit.to_string(),
            Choice::Wonders if s.wonders == 0 => w.off.clone(),
            Choice::Wonders => s.wonders.to_string(),
            Choice::Variant => w.variants.get(&s.variant).cloned().unwrap_or_default(),
            Choice::Difficulty => pick(&w.difficulties, usize::from(s.difficulty)),
            Choice::Speed => pick(&w.speeds, usize::from(s.speed)),
        };
        assert!(text.len() < 1024, "a short value");
        assert!(choice != Choice::Population || !text.is_empty(), "a limit always shows");
        assert!(s.map_size < crate::setup::SIZES, "a size of the list");
        text
    }
}

/// The Game Type combo's entry for the option's value (`FUN_005cd0f3`: type 1, a scenario, is
/// entry 2, and type 2, a saved game, is entry 1).
fn game_type_entry(game_type: u8) -> u32 {
    let entry = match game_type {
        1 => 2,
        2 => 1,
        _ => 0,
    };
    assert!(entry < u32::from(crate::setup::GAME_TYPES), "an entry of the list");
    entry
}

/// The lobby's controls from `dbuicontrols` (form 26): each one's layout, border, font height
/// (`dbuifonts`) and text colour.
fn controls(root: &std::path::Path) -> Result<BTreeMap<u32, Control>, String> {
    use db::generated::dbuicontrols::{RECORD_BYTES, Row};
    let read =
        |name: &str| std::fs::read(root.join("game/data/db").join(name)).map_err(|e| e.to_string());
    let bytes = read("dbuicontrols.dat")?;
    let table = db::Table::parse(&bytes, RECORD_BYTES).map_err(|e| format!("{e:?}"))?;
    let fonts_bytes = read("dbuifonts.dat")?;
    let fonts = db::Table::parse(&fonts_bytes, db::generated::dbuifonts::RECORD_BYTES)
        .map_err(|e| format!("{e:?}"))?;
    let mut wanted: Vec<u32> = vec![START, VICTORY_BOX, GAME_TYPE_COMBO, RECORD_BOX];
    wanted.extend(Check::ALL.iter().map(|c| c.control()));
    wanted.extend(CITIZEN_COMBOS..CITIZEN_COMBOS + SLOT_COUNT);
    wanted.extend(OPTIONS.iter().map(|(p, _)| *p));
    for first in [KIND_COMBOS, TEAM_COMBOS, COLOUR_BUTTONS] {
        wanted.extend(first..first + SLOT_COUNT);
    }
    let mut found = BTreeMap::new();
    for position in wanted {
        let Some(row) = table.record(position).and_then(Row::new) else { continue };
        if row.form_id() != SETUP_FORM {
            return Err(format!("control {position} is not the setup form's"));
        }
        let font = u32::try_from(row.font_index()).ok().and_then(|f| fonts.record(f));
        let height =
            font.and_then(db::generated::dbuifonts::Row::new).map_or(12, |f| f.height_pixels());
        let channel = |v: u32| v.min(255);
        #[allow(clippy::cast_precision_loss, reason = "a small height")]
        let control = Control {
            layout: crate::hud::layout_of_control(&row),
            border: u32::try_from(row.border_thickness_pixels().clamp(0, 8)).expect("clamped"),
            size: height.clamp(6, 64) as f32,
            colour: channel(row.text_red()) << 16
                | channel(row.text_green()) << 8
                | channel(row.text_blue()),
        };
        found.insert(position, control);
    }
    assert!(
        found.len() <= 4 + crate::lobby_messages::CHECK_COUNT + OPTIONS.len() + 5 * SLOTS,
        "the lobby's controls"
    );
    assert!(found.values().all(|c| c.colour >> 24 == 0), "plain colours");
    assert!(found.values().all(|c| c.border <= 8 && c.size >= 6.0), "thin borders, readable text");
    Ok(found)
}

/// The lobby's words: the slots' kinds, the options' values by the string ids the original
/// uses, the starting resources' and variants' names from their records and the
/// map types by file name.
fn words(root: &std::path::Path, choices: &crate::setup::Choices) -> Words {
    let dll = crate::hud::language(root);
    let dll = dll.as_deref();
    let ids = |first: u32, count: u32| (first..first + count).map(|id| string(dll, id)).collect();
    let (resource_names, variant_names) = name_ids(root);
    let made = Words {
        kinds: [HUMAN, COMPUTER, OPEN, CLOSED].map(|id| string(dll, id)),
        person: None,
        difficulties: DIFFICULTY_NAMES.iter().map(|id| string(dll, *id)).collect(),
        sizes: ids(SIZE_NAMES, u32::from(crate::setup::SIZES)),
        epochs: ids(EPOCH_NAMES, u32::from(crate::setup::EPOCHS) + 1),
        resources: resource_names.iter().map(|id| string(dll, *id)).collect(),
        variants: choices
            .variants
            .iter()
            .filter_map(|v| Some((*v, string(dll, *variant_names.get(usize::from(*v))?))))
            .collect(),
        map_types: crate::skirmish::map_types(root),
        speeds: SPEED_NAMES.iter().map(|id| string(dll, *id)).collect(),
        off: string(dll, OFF),
        game_types: GAME_TYPE_NAMES.iter().map(|id| string(dll, *id)).collect(),
    };
    assert_eq!(made.sizes.len(), usize::from(crate::setup::SIZES), "a name a size");
    assert!(made.resources.len() <= 64, "a few presets");
    assert_eq!(made.epochs.len(), usize::from(crate::setup::EPOCHS) + 1, "and the random one");
    made
}

/// The string ids that name the starting resources the lobby lists, and every game variant by
/// position, from their records.
fn name_ids(root: &std::path::Path) -> (Vec<u32>, Vec<u32>) {
    use db::generated::{dbgamevariant, dbstartingresources};
    let read = |name: &str| std::fs::read(root.join("game/data/db").join(name)).unwrap_or_default();
    let id = |v: i32| u32::try_from(v).unwrap_or(0);
    let bytes = read("dbstartingresources.dat");
    let table = db::Table::parse(&bytes, dbstartingresources::RECORD_BYTES).ok();
    let rows = table.iter().flat_map(|t| (0..t.count()).filter_map(|p| t.record(p)));
    let resources: Vec<u32> = rows
        .filter_map(dbstartingresources::Row::new)
        .filter(|r| r.index() >= 0)
        .map(|r| id(r.name_string_id()))
        .collect();
    let bytes = read("dbgamevariant.dat");
    let table = db::Table::parse(&bytes, dbgamevariant::RECORD_BYTES).ok();
    let rows = table.iter().flat_map(|t| (0..t.count()).filter_map(|p| t.record(p)));
    let variants: Vec<u32> =
        rows.map(|r| dbgamevariant::Row::new(r).map_or(0, |r| id(r.name_string_id()))).collect();
    assert!(resources.len() < 256 && variants.len() < 256, "small tables");
    assert!(resources.iter().chain(&variants).all(|id| *id < 1 << 16), "string table ids");
    (resources, variants)
}

#[cfg(test)]
mod tests {
    use super::{Lobby, SETUP_FORM};
    use crate::setup::{Kind, Problem};
    use platform::{Button, Event};

    /// A release of `button` at the middle of control `position`.
    fn click(lobby: &Lobby, position: u32, button: Button) -> Event {
        let place = lobby.place(position, (800, 600)).unwrap();
        #[allow(clippy::cast_possible_truncation, reason = "pixels")]
        let (x, y) =
            (((place.left + place.right) / 2.0) as i32, ((place.top + place.bottom) / 2.0) as i32);
        Event::MouseUp { button, x, y }
    }

    /// With the user's data present, the setup screen drives the setup by clicks: slot 3's
    /// player combo adds a computer player, its colour button steps back on the right button,
    /// the map size drop-down steps forward, victory's box clears; putting everyone on one team
    /// makes Start refuse, and a clean setup makes Start hand over its settings. The screen
    /// draws its rows and options.
    #[test]
    fn the_setup_screen_drives_the_setup() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Some(mut lobby) = Lobby::load(&root, 5) else {
            eprintln!("no game data; skipping");
            return;
        };
        let size = (800, 600);
        let events = [click(&lobby, super::KIND_COMBOS + 2, Button::Left)];
        assert_eq!(lobby.click(&events, size), None);
        assert_eq!(lobby.setup.settings.slots[2].kind, Kind::Computer, "a third player");
        let before = lobby.setup.settings.clone();
        lobby.click(&[click(&lobby, super::COLOUR_BUTTONS + 2, Button::Right)], size);
        assert_eq!(lobby.setup.settings, before, "a computer player shows no colour to step");
        let colour = before.slots[0].colour;
        lobby.click(&[click(&lobby, super::COLOUR_BUTTONS, Button::Right)], size);
        assert_ne!(lobby.setup.settings.slots[0].colour, colour, "the person's own steps");
        lobby.click(&[click(&lobby, 2680, Button::Left)], size);
        assert_eq!(lobby.setup.settings.map_size, 2, "small to medium");
        lobby.click(&[click(&lobby, super::VICTORY_BOX, Button::Left)], size);
        assert!(lobby.setup.settings.victory, "the hidden box takes no click");
        for slot in [0, 1, 2] {
            lobby.click(&[click(&lobby, super::TEAM_COMBOS + slot, Button::Left)], size);
        }
        assert_eq!(lobby.click(&[click(&lobby, super::START, Button::Left)], size), None);
        assert_eq!(lobby.problem, Some(Problem::OneTeam), "everyone on one team");
        lobby.click(&[click(&lobby, super::TEAM_COMBOS + 2, Button::Left)], size);
        assert_eq!(lobby.problem, None, "a change clears the refusal");
        let started = lobby.click(&[click(&lobby, super::START, Button::Left)], size);
        assert_eq!(started.as_ref(), Some(&lobby.setup.settings), "Start hands the settings over");
        let hud = crate::hud::Hud::load(&root, SETUP_FORM).unwrap();
        let mut pixels = vec![0u32; 800 * 600];
        assert!(
            lobby.draw(&hud, size, &mut view::interface::Canvas::new(&mut pixels)) > 20,
            "rows and options drawn"
        );
        assert!(pixels.iter().any(|p| *p != 0), "something on the screen");
    }
}

#[cfg(test)]
mod lobby_controls_tests {
    use super::Lobby;
    use platform::{Button, Event};

    fn click(lobby: &Lobby, position: u32, button: Button) -> Event {
        let place = lobby.place(position, (800, 600)).unwrap();
        #[allow(clippy::cast_possible_truncation, reason = "pixels")]
        let (x, y) =
            (((place.left + place.right) / 2.0) as i32, ((place.top + place.bottom) / 2.0) as i32);
        Event::MouseUp { button, x, y }
    }

    fn lobby() -> Option<Lobby> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let lobby = Lobby::load(&root, 5);
        if lobby.is_none() {
            eprintln!("no game data; skipping");
        }
        lobby
    }

    /// Game Type (`005cf2e5`): a game alone shows a label that takes no click, and the
    /// entries map to the option's values (a scenario is entry 2, a saved game entry 1).
    #[test]
    fn the_game_type_is_a_label_alone() {
        let Some(mut lobby) = lobby() else { return };
        let size = (800, 600);
        lobby.click(&[click(&lobby, super::GAME_TYPE_COMBO, Button::Left)], size);
        assert_eq!(lobby.setup.settings.extras.game_type, 0, "the type stays a random map");
        assert_eq!(super::game_type_entry(1), 2, "a scenario is entry 2");
        assert_eq!(super::game_type_entry(2), 1, "a saved game is entry 1");
    }

    /// The citizen bonus (`005c992b`): every block starts at `dbworld` row 48's 5; each click
    /// steps the entry and the block's count is the entry plus one, from 20 round to 1.
    #[test]
    fn the_citizen_bonus_combo_sets_the_count() {
        let Some(mut lobby) = lobby() else { return };
        let size = (800, 600);
        assert_eq!(lobby.setup.settings.extras.citizens, [5; crate::setup::SLOTS], "row 48");
        lobby.click(&[click(&lobby, super::CITIZEN_COMBOS, Button::Left)], size);
        assert_eq!(lobby.setup.settings.extras.citizens[0], 6);
        lobby.setup.settings.extras.citizens[0] = 20;
        lobby.click(&[click(&lobby, super::CITIZEN_COMBOS, Button::Left)], size);
        assert_eq!(lobby.setup.settings.extras.citizens[0], 1, "entry 0 sends 1");
        lobby.click(&[click(&lobby, super::CITIZEN_COMBOS, Button::Right)], size);
        assert_eq!(lobby.setup.settings.extras.citizens[0], 20, "one back");
        assert!(!lobby.choose_citizens(0, 19), "the block's own entry sends nothing");
        assert!(lobby.choose_citizens(1, 19), "the list's last entry");
        assert_eq!(lobby.setup.settings.extras.citizens[1], 20);
        assert!(!lobby.choose_citizens(5, 3), "an open seat has no bonus");
    }

    /// Record Games and Victory Allowed are hidden for everyone (`005cd0f3`), so a click on
    /// either changes nothing; the recording option still travels with the settings.
    #[test]
    fn the_hidden_boxes_take_no_click() {
        let Some(mut lobby) = lobby() else { return };
        let before = lobby.setup.settings.clone();
        for control in [super::RECORD_BOX, super::VICTORY_BOX] {
            lobby.click(&[click(&lobby, control, Button::Left)], (800, 600));
        }
        assert_eq!(lobby.setup.settings, before, "no box there");
        lobby.setup.settings.extras.record_games = true;
        let back = crate::setup::Settings::parse(&lobby.setup.settings.encode()).unwrap();
        assert!(back.extras.record_games, "it travels with the settings");
    }

    /// Reveal Map, Team Islands, Lock Teams, Lock Speed and Cheat Codes (`005cee29`, `005ceed9`,
    /// `005cf039`, `005cf199`, `005cf0e9`): each click flips its own flag as Record Games does,
    /// and the flags travel with the setup text.
    #[test]
    fn the_other_game_option_boxes_set_their_flags() {
        use crate::lobby_messages::Check;
        let Some(mut lobby) = lobby() else { return };
        let size = (800, 600);
        for (at, check) in Check::ALL.into_iter().enumerate() {
            let before = lobby.setup.settings.extras.checks;
            lobby.click(&[click(&lobby, check.control(), Button::Left)], size);
            let flags = lobby.setup.settings.extras.checks;
            let differing =
                (0..flags.len()).filter(|n| flags[*n] != before[*n]).collect::<Vec<_>>();
            assert_eq!(differing, [at], "only {check:?} flips");
            let back = crate::setup::Settings::parse(&lobby.setup.settings.encode()).unwrap();
            assert_eq!(back.extras.checks, flags, "it travels with the settings");
            lobby.click(&[click(&lobby, check.control(), Button::Left)], size);
            assert_eq!(lobby.setup.settings.extras.checks, before, "{check:?} back");
        }
    }
}

#[cfg(test)]
mod robust_tests;
