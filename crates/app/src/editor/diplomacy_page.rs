//! The players tab's diplomacy page: the stances between every two players, and the Game Options.
//!
//! **The original [sure].** `DiplomacyPanelBuild_005672ac` lays it out on the 800 × 600 design:
//! "Mutual Diplomacy Settings" (string 0x7710) at (7, 50) over a triangle of buttons, and "Game
//! Options" (0x761d) at (600, 50) over six settings.
//!
//! *The triangle* (`DiplomacyGridCreateRow` 0056835a): for players p < q a button 22 square at
//! (162 + 25 (q - 1), 125 + 25 (p - 1)), the column numbers at y 100, the row numbers at x 137 and
//! the names from x 7 (`DiplomacyGridCreateLabels` 005685a3). The rows and columns past the
//! players the scenario has are hidden (`DiplomacyGridShowPlayers` 00568279). A button shows the
//! greater of the two players' stances (`DiplomacyGridLoadFromScenario` 0056842d), 0 allied and 1
//! hostile; a press turns it (`EESEUIBDiplomacy::ButtonUp` 00567277) and both players take it
//! (`DiplomacyGridApplyToWorld` 005688b9). Its picture (`DiplomacyCreateStanceBitmaps` 00566f6e,
//! `UpdateBitmaps` 00567211) is 23 texels square in `textures\SE Buttons` at (46 × stance, 230):
//! green for allies, red for enemies; the one 23 to its right is shown while it is pressed.
//!
//! *The options*, down from (600, 100): Game Unit Limit (0x76f0), a slider over `dbworld` row
//! 26's range with its value beside it, and the limit shared by the players (0x76f1, "Per
//! Player", the limit over their number); Wonders For Victory (0x76f2), a slider from 0 to 6; and
//! four boxes: Victory Allowed (0x76f3), Teams Locked (0x76f4), Cheat Codes (0x76f5) and Unit
//! Improvements (0x76f6). They are the world's `+0xd0`, `+0xb88`, `+0xb96`, `+0xb9f`, `+0xb9a` and
//! `+0xb9b`, which the world chunk keeps, and all but the last are also written to its copy of the
//! game's options (`+0x3f0`, `+0x3f4`, `+0x400`, `+0x401`, `+0x404`), which the file's header
//! keeps.
//!
//! **The port's [port].** Each press is written at once, as one step of the history, where the
//! original writes the page when the tab is left; a pair no one presses keeps stances that
//! differ, which the original evens out to the greater. The button's help is its stance's
//! (`UpdateBitmaps` 00567211 sets `+0x8c`: 0x2198 while allied, 0x2199 while hostile), shown as
//! the panel's other tips are (`toolbar::tip`, through [`tip_key`]).

use super::Editing;
use super::panel::{Action, Control, Slider, Widget, button, label, rect};
use super::tools::PlayerRow;
use view::layout::Rectangle;

/// A press on the page: the stance between two players, a slider moved, a box turned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Press {
    Stance(u32, u32),
    UnitLimit(i32),
    Wonders(i32),
    Turn(Flag),
}

impl Press {
    /// A slider's press at `value`; another press as it is.
    pub(super) fn at(self, value: i32) -> Press {
        match self {
            Press::UnitLimit(_) => Press::UnitLimit(value),
            Press::Wonders(_) => Press::Wonders(value),
            other => other,
        }
    }
}

/// The page's four boxes, from the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Flag {
    Victory,
    TeamsLocked,
    Cheats,
    Improvements,
}

const FLAGS: [(Flag, u32); 4] = [
    (Flag::Victory, 0x76f3),
    (Flag::TeamsLocked, 0x76f4),
    (Flag::Cheats, 0x76f5),
    (Flag::Improvements, 0x76f6),
];

/// The game's options as the page shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Options {
    pub unit_limit: u32,
    pub wonders: u32,
    /// In the order of [`FLAGS`].
    pub flags: [bool; 4],
}

/// The most wonders the slider asks for.
const WONDERS_MAX: i32 = 6;
/// The header's option words and flags that hold them (`scenario::header::GameOptions`).
const WORD_UNIT_LIMIT: usize = 7;
const WORD_WONDERS: usize = 8;
const FLAG_AT: [usize; 3] = [0, 1, 4];

/// The page's strings, by id, with what they say without the user's; and the unit limit's range.
#[derive(Clone, Debug)]
pub(super) struct Words {
    texts: [String; 9],
    range: (i32, i32),
}

const STRINGS: [(u32, &str); 9] = [
    (0x7710, "Mutual Diplomacy Settings"),
    (0x761d, "Game Options"),
    (0x76f0, "Game Unit Limit"),
    (0x76f1, "Per Player"),
    (0x76f2, "Wonders For Victory"),
    (0x76f3, "Victory Allowed"),
    (0x76f4, "Teams Locked"),
    (0x76f5, "Cheat Codes"),
    (0x76f6, "Unit Improvements"),
];

impl Words {
    /// [`Words::load`] with the range `root`'s `dbworld` gives, or the shipped one without it.
    pub(super) fn of(root: &std::path::Path, string: &dyn Fn(u32) -> Option<String>) -> Words {
        let range = crate::skirmish::population_range(root).map_or((50, 1200), |(range, _)| range);
        Words::load(string, range)
    }

    /// The strings, and the range of the unit limit from `dbworld` (`skirmish`).
    pub(super) fn load(string: &dyn Fn(u32) -> Option<String>, range: (u32, u32)) -> Words {
        let texts = STRINGS.map(|(id, plain)| {
            string(id).filter(|t| !t.is_empty()).unwrap_or_else(|| plain.to_owned())
        });
        let held = |n: u32| i32::try_from(n).unwrap_or(1200);
        let words = Words { texts, range: (held(range.0), held(range.1).max(held(range.0) + 1)) };
        assert!(words.range.0 < words.range.1, "a range");
        assert!(words.texts.iter().all(|t| !t.is_empty()), "every one says something");
        words
    }

    fn get(&self, id: u32) -> &str {
        let at = STRINGS.iter().position(|(each, _)| *each == id).expect("a string of the page");
        let text = &self.texts[at];
        assert!(!text.is_empty(), "every one says something");
        text
    }
}

/// The picture of a button for `stance` in `textures\SE Buttons` ([`Press::Stance`]).
pub(super) fn picture(hostile: bool) -> Rectangle {
    let texels = rect(if hostile { 46.0 } else { 0.0 }, 230.0, 23.0, 23.0);
    assert!(texels.right <= 256.0, "inside the texture");
    assert!(texels.bottom <= 256.0, "inside the texture");
    texels
}

/// Whether the button of players `a` and `b` shows them hostile: the greater of their stances.
fn hostile(a: &PlayerRow, b: &PlayerRow) -> bool {
    let stance = a.diplomacy[b.index as usize].max(b.diplomacy[a.index as usize]);
    assert!(a.index != b.index, "two players");
    assert!(a.index > 0 && b.index > 0, "not the world");
    stance != 0
}

/// The stance buttons' help strings (`UpdateBitmaps` 00567211), allied then hostile, with
/// what they say without the user's strings.
pub(super) const STANCE_TIPS: [(u32, &str); 2] = [
    (0x2198, "Players currently Allies.  Click to make them Enemies."),
    (0x2199, "Players currently Enemies.  Click to make them Allies."),
];

/// The action the tips list keys a control's help by: a stance button's is its stance's,
/// `Stance(0, 0)` allied and `Stance(0, 1)` hostile (`on`), since its own action names its
/// pair; any other control's is its own action.
pub(super) fn tip_key(action: Action, on: bool) -> Action {
    let Action::Diplomacy(Press::Stance(p, q)) = action else { return action };
    assert!(p != q, "two players");
    let key = Action::Diplomacy(Press::Stance(0, u32::from(on)));
    assert!(key != action, "no pair is (0, _): the world has no button");
    key
}

/// The page's controls.
pub(super) fn controls(
    players: &[PlayerRow],
    options: Option<Options>,
    words: &Words,
    all: &mut Vec<Control>,
) {
    #[allow(clippy::cast_precision_loss, reason = "sixteen players")]
    let place = |n: u32| n as f32 * 25.0;
    all.push(label(7.0, 50.0, words.get(0x7710)));
    for (at, row) in players.iter().enumerate() {
        let down = 125.0 + place(row.index - 1);
        if row.index > 1 {
            all.push(label(162.0 + place(row.index - 1), 100.0, &row.index.to_string()));
        }
        let later = &players[at + 1..];
        if !later.is_empty() {
            all.push(label(7.0, down, &row.name));
            all.push(label(137.0, down, &row.index.to_string()));
        }
        for other in later {
            let r = rect(162.0 + place(other.index - 1), down, 22.0, 22.0);
            let press = Press::Stance(row.index, other.index);
            all.push(button(r, "", Action::Diplomacy(press), hostile(row, other)));
        }
    }
    all.push(label(600.0, 50.0, words.get(0x761d)));
    if let Some(options) = options {
        options_controls(options, players.len(), words, all);
    }
    assert!(players.len() <= 16, "at most sixteen players");
    assert!(all.len() >= 2, "the two titles");
}

/// The Game Options' controls, for `players` players.
fn options_controls(options: Options, players: usize, words: &Words, all: &mut Vec<Control>) {
    let mut slider = |y: f32, (low, high): (i32, i32), at: u32, press: fn(i32) -> Press| {
        assert!(low <= high, "a range in order");
        let at = i32::try_from(at).unwrap_or(high).clamp(low, high);
        let mut track =
            button(rect(600.0, y, 124.0, 19.0), "", Action::Diplomacy(press(at)), false);
        track.slider = Some(Slider { low, high, at });
        all.push(track);
    };
    slider(115.0, words.range, options.unit_limit, Press::UnitLimit);
    slider(170.0, (0, WONDERS_MAX), options.wonders, Press::Wonders);
    let each = options.unit_limit as usize / players.max(1);
    let labels = [
        (600.0, 100.0, words.get(0x76f0).to_owned()),
        (725.0, 115.0, options.unit_limit.to_string()),
        (600.0, 135.0, words.get(0x76f1).to_owned()),
        (725.0, 135.0, each.to_string()),
        (600.0, 155.0, words.get(0x76f2).to_owned()),
        (725.0, 170.0, options.wonders.to_string()),
    ];
    all.extend(labels.iter().map(|(x, y, text)| label(*x, *y, text)));
    for (at, (flag, caption)) in FLAGS.into_iter().enumerate() {
        #[allow(clippy::cast_precision_loss, reason = "four boxes")]
        let r = rect(600.0, 194.0 + at as f32 * 24.0, 174.0, 19.0);
        let press = Action::Diplomacy(Press::Turn(flag));
        let mut box_ = button(r, words.get(caption), press, options.flags[at]);
        box_.widget = Widget::CheckBox;
        all.push(box_);
    }
    assert!(players <= 16, "at most sixteen players");
    assert!(each <= options.unit_limit as usize, "a share of the limit");
}

impl Editing {
    /// The file's world chunk, unpacked, with its version; none without one.
    fn world_chunk(&self) -> Option<(Vec<u8>, (u32, u32))> {
        let parsed = scenario::Scenario::parse(&self.base).ok()?;
        let mut chunks = parsed.chunks().filter_map(Result::ok);
        let chunk = chunks.find(|c| c.kind == scenario::ChunkKind::World)?;
        let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
        chunk.read_into(&mut body).ok()?;
        assert!(!body.is_empty(), "a chunk with settings");
        assert!(body.len() <= chunk.unpacked_bytes() as usize, "the whole chunk");
        Some((body, (chunk.major, chunk.minor)))
    }

    /// The game's options as the world chunk keeps them.
    pub(super) fn game_options(&self) -> Option<Options> {
        let (chunk, version) = self.world_chunk()?;
        let read = scenario::world::read(&chunk, version).ok()?;
        let flags = [read.teams_locked, read.cheats_allowed, read.unit_improvements];
        let [locked, cheats, improvements] = flags.map(|f| f != 0);
        assert!(!chunk.is_empty(), "a chunk with settings");
        Some(Options {
            unit_limit: read.population_limit,
            wonders: read.wonders_needed,
            flags: [read.victory_allowed, locked, cheats, improvements],
        })
    }

    /// Writes the game's options into the world chunk and the header's; whether both took them.
    fn set_game_options(&mut self, options: Options) -> bool {
        let Some((mut chunk, version)) = self.world_chunk() else { return false };
        let Ok(now) = scenario::world::read(&chunk, version) else { return false };
        let [victory, locked, cheats, improvements] = options.flags;
        let played = scenario::world::Played {
            population_limit: options.unit_limit,
            wonders_needed: options.wonders,
            victory_allowed: victory,
            time_of_day: now.time_of_day,
            game_speed: now.game_speed,
            herd_counter: now.herd_counter,
            unit_improvements: u8::from(improvements),
            teams_locked: u8::from(locked),
            cheats_allowed: u8::from(cheats),
            town_counter: now.town_counter,
        };
        if scenario::world::set_settings(&mut chunk, version, played).is_err() {
            return false;
        }
        let body = [(scenario::ChunkKind::World, &chunk[..])];
        let mut file = vec![0u8; self.base.len() + chunk.len() + 64];
        let Ok(length) = scenario::replace_chunks(&self.base, &body, &mut file) else {
            return false;
        };
        file.truncate(length as usize);
        let before = std::mem::replace(&mut self.base, file);
        let headed = self.edit_header(&mut |header| {
            header.options.words[WORD_UNIT_LIMIT] = options.unit_limit;
            header.options.words[WORD_WONDERS] = options.wonders;
            for (at, on) in FLAG_AT.into_iter().zip(options.flags) {
                header.options.flags[at] = u8::from(on);
            }
            true
        });
        if !headed {
            self.base = before;
        }
        assert!(!headed || self.game_options() == Some(options), "the options read back");
        assert!(!self.base.is_empty(), "a scenario");
        headed
    }

    /// Rewrites the file's header with `edit` made, which may refuse; whether it took.
    pub(super) fn edit_header(
        &mut self,
        edit: &mut dyn FnMut(&mut scenario::header::SaveHeader<'_>) -> bool,
    ) -> bool {
        let Ok(parsed) = scenario::Scenario::parse(&self.base) else { return false };
        let Ok(mut header) = scenario::header::read(parsed.header_bytes) else { return false };
        if !edit(&mut header) {
            return false;
        }
        let mut bytes = vec![0u8; parsed.header_bytes.len() + 64];
        let Ok(length) = scenario::header::write(&header, &mut bytes) else { return false };
        bytes.truncate(length as usize);
        let mut file = vec![0u8; self.base.len() + 64];
        let Ok(length) = scenario::replace_header(&self.base, &bytes, &mut file) else {
            return false;
        };
        file.truncate(length as usize);
        self.base = file;
        assert!(!self.base.is_empty(), "a scenario");
        assert!(!bytes.is_empty(), "a header");
        true
    }

    /// A press on the page; whether it changed the scenario.
    pub(super) fn press_diplomacy(&mut self, press: Press) -> bool {
        if let Press::Stance(player, other) = press {
            return self.toggle_stance(player, other);
        }
        let Some(now) = self.game_options() else { return false };
        let mut next = now;
        let held = |n: i32| u32::try_from(n).unwrap_or(0);
        match press {
            Press::Stance(..) => {}
            Press::UnitLimit(limit) => next.unit_limit = held(limit),
            Press::Wonders(wonders) => next.wonders = held(wonders.min(WONDERS_MAX)),
            Press::Turn(flag) => {
                let at = FLAGS.iter().position(|(each, _)| *each == flag).expect("one of four");
                next.flags[at] = !now.flags[at];
            }
        }
        assert!(next.wonders <= now.wonders.max(6), "within the slider");
        next != now && self.set_game_options(next)
    }

    /// Turns the stance between players `player` and `other`, both ways: hostile where the
    /// button shows them allied, else allied; whether it changed.
    pub(super) fn toggle_stance(&mut self, player: u32, other: u32) -> bool {
        let rows = self.player_rows();
        let row = |index: u32| rows.iter().find(|r| r.index == index);
        let (Some(a), Some(b)) = (row(player), row(other)) else { return false };
        if player == other {
            return false;
        }
        let next = u32::from(!hostile(a, b));
        let mut set = |from, to| scenario::players::set_stance(&mut self.players, from, to, next);
        let done = set(player, other) == Ok(true) && set(other, player) == Ok(true);
        assert!(next <= 1, "allied or hostile");
        assert!(done, "two players of the chunk");
        done
    }
}

#[cfg(test)]
mod tests {
    use super::super::panel::Action;
    use super::super::tests::waterloo;
    use super::{Flag, Press, Words, controls};

    /// With the user's data, Waterloo's diplomacy page: the triangle's buttons stand where the
    /// original puts them, a press on one turns both players' stances, and each Game Option is
    /// saved in the world chunk and the header's options, nothing else of them changed.
    #[test]
    fn the_page_sets_the_stances_and_the_options() {
        let Some((mut editing, copy)) = waterloo("diplomacy-page") else { return };
        let _ = std::fs::remove_file(copy);
        let (rows, options) = (editing.player_rows(), editing.game_options().unwrap());
        let mut all = Vec::new();
        controls(&rows, Some(options), &Words::load(&|_| None, (50, 1200)), &mut all);
        let press = Action::Diplomacy(Press::Stance(1, 2));
        let r = all.iter().find(|c| c.action == Some(press)).unwrap().rect;
        assert_eq!((r.left, r.top, r.right, r.bottom), (187.0, 125.0, 209.0, 147.0));
        let pairs =
            all.iter().filter(|c| matches!(c.action, Some(Action::Diplomacy(Press::Stance(..)))));
        assert_eq!(pairs.count(), rows.len() * (rows.len() - 1) / 2, "a button a pair");
        let shown = rows[0].diplomacy[2].max(rows[1].diplomacy[1]);
        assert!(editing.press_diplomacy(Press::Stance(1, 2)), "turned");
        let now = editing.player_rows();
        let turned = u32::from(shown == 0);
        assert_eq!((now[0].diplomacy[2], now[1].diplomacy[1]), (turned, turned), "both ways");
        assert!(editing.press_diplomacy(Press::UnitLimit(777)));
        assert!(editing.press_diplomacy(Press::Wonders(if options.wonders == 4 { 5 } else { 4 })));
        for flag in [Flag::Victory, Flag::TeamsLocked, Flag::Cheats, Flag::Improvements] {
            assert!(editing.press_diplomacy(Press::Turn(flag)), "{flag:?}");
        }
        let after = editing.game_options().unwrap();
        assert_eq!(after.unit_limit, 777);
        assert_eq!(after.flags, options.flags.map(|on| !on), "every box turned");
        let file = super::super::packed_file(&editing).unwrap();
        let parsed = scenario::Scenario::parse(&file).unwrap();
        let header = scenario::header::read(parsed.header_bytes).unwrap();
        assert_eq!((header.options.words[7], header.options.words[8]), (777, after.wonders));
        let flags = [0, 1, 4].map(|at: usize| header.options.flags[at] != 0);
        assert_eq!(flags, [after.flags[0], after.flags[1], after.flags[2]], "the header's");
    }
}
