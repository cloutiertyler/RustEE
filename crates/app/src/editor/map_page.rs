//! The Map tab (`EEUIFSEMap::EEUIFSEMap_0059198c`) at its constructor's rectangles: three radios
//! choose what Create Map makes (Blank 0x6e, Random 0x6f, Seed 0x6d), and each shows its own
//! controls (`UIRBMap::Check` 005916ad after `HideControls` 00591811): a blank map's width,
//! height and default terrain, or a random map's size and type with a seed the game draws
//! (shown after it is made) or the person types.
//!
//! Create Map (`UIBMap::ButtonUp` 00591697) runs `ScenarioEditorCreateRandomMap_00593a23`: a
//! blank map of the width and height chosen, after which a seed is drawn all the same, or a
//! random map from the seed, drawn from 0 to 1,000,000 for Random and typed for Seed.
//!
//! The constructor starts the width and height combo boxes on their first line, so a new map
//! is 15 by 15 until they are changed **[sure: nothing chooses a line]**.
//!
//! Blank also shows Elevation File (label 0x74, string 0x7712, 200 wide 15 right of Map Height)
//! over a file combo box (0x75, tip 0x2afe) listing `<NONE>` and the `.dat` files of
//! `data\Scenarios\Elevation Maps` (`height_file`). With a file chosen
//! (`EEUIFSEMap::ShowElevationControls` 00593b92, from the combo's event 0x3eb **[likely]**) four
//! labels 149 wide and number boxes 48 wide of six digits beside them show, 30, 45, 60 and 75 under
//! the label's foot: Water Depth (0x7b/0x7c, string 0x7714), Water Cutoff (0x7a/0x7d, 0x7713),
//! Land Height (0x77/0x79, 0x7715) and Land Cutoff (0x76/0x78, 0x7716), each starting at "0";
//! Map Height and its box hide, since the picture's shape gives the second side.

use super::boxes::{self, Open, PanelBox};
use super::panel::{Action, Control, Widget, button, rect};
use view::layout::Rectangle;

/// The sides the width and height combo boxes list (`DAT_008ae830`, 25 numbers).
pub(super) const SIDES: [u32; 25] = [
    15, 25, 50, 60, 70, 75, 80, 90, 100, 125, 130, 135, 140, 145, 150, 155, 160, 165, 175, 200,
    225, 250, 300, 350, 400,
];
const _: () = assert!(SIDES[24] <= scenario::map::SIDE_MAX, "a side the map takes");
/// The highest seed the editor draws (`URandomIntegers::Generate(0, 1000000)`).
pub(super) const SEED_MAX: i32 = 1_000_000;
/// The characters the seed's edit box takes (0x70, its limit 6).
pub(super) const SEED_DIGITS: usize = 6;

/// What Create Map makes: the radio checked. Blank is checked at first (its constructor's flag).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Kind {
    #[default]
    Blank,
    Random,
    Seed,
}

/// The Map tab's choices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Choice {
    pub kind: Kind,
    /// The lines of the width's and height's combo boxes.
    pub width: usize,
    pub height: usize,
    /// The default terrain's line among the terrains listed.
    pub terrain: usize,
    pub map_type: usize,
    pub map_size: usize,
    /// The seed typed, and the one last drawn (label 0x71, `0` before a map is made).
    pub seed: String,
    pub drawn: u32,
    /// Whether the seed's box has the keyboard.
    pub typing: bool,
    /// The elevation file's line: 0 `<NONE>`, else a file.
    pub elevation: usize,
    /// The four number boxes' texts, by [`NUMBERS`], and the one being typed into.
    pub numbers: [String; 4],
    pub typing_number: Option<usize>,
}

/// The number boxes, as `height_file::scales` takes them: Land Cutoff (0x78), Land Height
/// (0x79), Water Depth (0x7c), Water Cutoff (0x7d); each with its label's string and its row
/// under the Elevation File label (Water Depth first).
pub(super) const NUMBERS: [(u32, u32, f32); 4] =
    [(0x78, 0x7716, 75.0), (0x79, 0x7715, 60.0), (0x7c, 0x7714, 30.0), (0x7d, 0x7713, 45.0)];
/// The digits a number box takes (the constructor's 6).
pub(super) const NUMBER_DIGITS: usize = 6;

impl Default for Choice {
    /// Blank, the first lines, no seed, `<NONE>` and each number box "0" (`DAT_008acae8`).
    fn default() -> Choice {
        let made = Choice {
            kind: Kind::Blank,
            width: 0,
            height: 0,
            terrain: 0,
            map_type: 0,
            map_size: 0,
            seed: String::new(),
            drawn: 0,
            typing: false,
            elevation: 0,
            numbers: core::array::from_fn(|_| "0".to_owned()),
            typing_number: None,
        };
        assert!(made.numbers.iter().all(|n| n == "0"), "each box at 0");
        assert!(made.typing_number.is_none() && !made.typing, "nothing typed");
        made
    }
}

impl Choice {
    /// The sides chosen, in tiles.
    pub(super) fn sides(&self) -> (u32, u32) {
        let side = |line: usize| SIDES[line.min(SIDES.len() - 1)];
        let sides = (side(self.width), side(self.height));
        assert!(sides.0 >= SIDES[0] && sides.1 >= SIDES[0], "listed sides");
        sides
    }

    /// The seed a random map takes: for Random one drawn with `clock` (`TMGetTime` seeds the
    /// generator) and kept to be shown, for Seed the number typed (`atoi`, 0 for none).
    pub(super) fn take_seed(&mut self, clock: u32) -> u32 {
        if self.kind == Kind::Seed {
            let typed = self.seed.parse().unwrap_or(0);
            assert!(typed < 10u32.pow(6), "six digits at most");
            return typed;
        }
        let mut random = rts_engine::random::Random::with_state(clock);
        self.drawn = u32::try_from(random.integer(0, SEED_MAX)).expect("not below zero");
        assert!(self.drawn <= SEED_MAX.unsigned_abs(), "within the draw");
        self.drawn
    }

    /// The elevation file chosen, by its name; none for `<NONE>`.
    pub(super) fn elevation_file<'w>(&self, words: &'w Words) -> Option<&'w str> {
        let name = self.elevation.checked_sub(1).and_then(|at| words.elevation_files.get(at));
        assert!(self.elevation <= words.elevation_files.len() || name.is_none(), "a line");
        name.map(String::as_str)
    }

    /// The four boxes' numbers as `GetTextAsInt` reads them (0 for none).
    pub(super) fn numbers(&self) -> [i32; 4] {
        let numbers = self.numbers.clone().map(|text| text.parse().unwrap_or(0));
        assert!(numbers.iter().all(|n| *n >= 0), "digits only");
        numbers
    }

    /// A character or a Backspace (none) typed into number box `at`.
    pub(super) fn type_number(&mut self, at: usize, typed: Option<char>) {
        let Some(text) = self.numbers.get_mut(at) else { return };
        match typed {
            Some(c) if c.is_ascii_digit() && text.len() < NUMBER_DIGITS => text.push(c),
            Some(_) => {}
            None => drop(text.pop()),
        }
        assert!(text.len() <= NUMBER_DIGITS, "a short number");
        assert!(text.chars().all(|c| c.is_ascii_digit()), "digits only");
    }

    /// A character or a Backspace (none) typed into the seed's box.
    pub(super) fn type_seed(&mut self, typed: Option<char>) {
        match typed {
            Some(c) if c.is_ascii_digit() && self.seed.len() < SEED_DIGITS => self.seed.push(c),
            Some(_) => {}
            None => drop(self.seed.pop()),
        }
        assert!(self.seed.len() <= SEED_DIGITS, "a short number");
        assert!(self.seed.chars().all(|c| c.is_ascii_digit()), "digits only");
    }
}

/// The words the tab shows: each caption of [`CAPTIONS`], and the combo boxes' lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Words {
    pub captions: Vec<String>,
    /// The terrains listed, with their names, in the database's order.
    pub terrains: Vec<(u8, String)>,
    /// The terrain, map type, size and side lines as the boxes show them.
    pub terrain_lines: Vec<String>,
    pub map_types: Vec<String>,
    pub map_sizes: Vec<String>,
    pub sides: Vec<String>,
    /// The height files (`height_file`) without their extension, and the combo's lines:
    /// `<NONE>`, then those; the captions of Elevation File and the four boxes.
    pub elevation_files: Vec<String>,
    pub elevation_lines: Vec<String>,
    pub elevation_captions: Vec<String>,
}

/// The tab's strings and the words without the user's DLL: Map Width, Map Height, Default
/// Terrain, Map Type, Map Size, Blank, Random, Seed, Create Map.
const CAPTIONS: [(u32, &str); 9] = [
    (0x4e2d, "Map Width"),
    (0x4e21, "Map Height"),
    (0x4e28, "Default Terrain"),
    (0x4e22, "Map Type"),
    (0x7795, "Map Size"),
    (0x4e25, "Blank"),
    (0x4e26, "Random"),
    (0x4e27, "Seed"),
    (0x4e2c, "Create Map"),
];
/// Elevation File, then the four boxes' captions in [`NUMBERS`]' order.
const ELEVATION_CAPTIONS: [(u32, &str); 5] = [
    (0x7712, "Elevation File"),
    (0x7716, "Land Cutoff"),
    (0x7715, "Land Height"),
    (0x7714, "Water Depth"),
    (0x7713, "Water Cutoff"),
];
/// A file combo's first line (0x4e29).
const NONE: u32 = 0x4e29;
/// The six map sizes' first string (0x7404 "Tiny" to 0x7409 "Gigantic").
const SIZE_STRING: u32 = 0x7404;

impl Words {
    /// The words from the user's strings, with the `terrains` listed and the map types.
    pub(super) fn new(
        string: &dyn Fn(u32) -> Option<String>,
        terrains: Vec<(u8, String)>,
        (map_types, elevation_files): (Vec<String>, Vec<String>),
    ) -> Words {
        let word = |id: u32, plain: &str| {
            string(id).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| plain.to_owned())
        };
        let sizes = ["Tiny", "Small", "Medium", "Large", "Huge", "Gigantic"];
        let words = Words {
            captions: CAPTIONS.iter().map(|(id, plain)| word(*id, plain)).collect(),
            terrain_lines: terrains.iter().map(|(_, name)| name.clone()).collect(),
            terrains,
            map_types,
            map_sizes: (0..).zip(sizes).map(|(at, plain)| word(SIZE_STRING + at, plain)).collect(),
            sides: SIDES.iter().map(u32::to_string).collect(),
            elevation_lines: core::iter::once(word(NONE, "<NONE>"))
                .chain(elevation_files.iter().cloned())
                .collect(),
            elevation_files,
            elevation_captions: ELEVATION_CAPTIONS.iter().map(|(id, p)| word(*id, p)).collect(),
        };
        assert_eq!(words.captions.len(), CAPTIONS.len(), "a word each");
        assert_eq!(words.map_sizes.len(), usize::from(crate::setup::SIZES), "a lobby's sizes");
        words
    }

    /// The lines of `which`, and the line chosen.
    pub(super) fn lines(&self, which: PanelBox, choice: &Choice) -> (&[String], usize) {
        let (lines, at): (&[String], usize) = match which {
            PanelBox::Width => (&self.sides, choice.width),
            PanelBox::Height => (&self.sides, choice.height),
            PanelBox::Terrain => (&self.terrain_lines, choice.terrain),
            PanelBox::MapType => (&self.map_types, choice.map_type),
            PanelBox::MapSize => (&self.map_sizes, choice.map_size),
            PanelBox::Elevation => (&self.elevation_lines, choice.elevation),
            _ => (&[], 0),
        };
        assert!(lines.len() < 1 << 16, "a bounded list");
        (lines, at)
    }

    /// The terrain a blank map starts with.
    pub(super) fn terrain(&self, choice: &Choice) -> u8 {
        let terrain = self.terrains.get(choice.terrain).or(self.terrains.first());
        assert!(self.terrains.len() == self.terrain_lines.len(), "a line each");
        terrain.map_or(0, |(terrain, _)| *terrain)
    }
}

/// The line chosen in one of the tab's boxes.
pub(super) fn choose(which: PanelBox, line: usize, choice: &mut Choice, words: &Words) {
    let count = words.lines(which, choice).0.len();
    let line = line.min(count.saturating_sub(1));
    match which {
        PanelBox::Width => choice.width = line,
        PanelBox::Height => choice.height = line,
        PanelBox::Terrain => choice.terrain = line,
        PanelBox::MapType => choice.map_type = line,
        PanelBox::MapSize => choice.map_size = line,
        PanelBox::Elevation => choice.elevation = line,
        _ => {}
    }
    assert!(choice.width < SIDES.len() && choice.height < SIDES.len(), "listed sides");
    assert!(line == 0 || line < count, "a line of the list");
}

/// A caption over a box: the text in the rectangle the constructor gives its label, 14 high (its
/// font's height).
fn caption(x: f32, y: f32, width: f32, text: &str) -> Control {
    let mut made = super::panel::label(x, y, text);
    made.rect = rect(x, y, width, CAPTION);
    assert!(made.action.is_none(), "words only");
    made
}

/// The controls' places. The labels Map Width and Map Height stand at (130, 448) and, 135 past the
/// first one's width, (210, 448), 74 wide; each box 5 under the label over it, 19 high; the
/// second label 5 under the first box; the radios from (25, 448), each a pixel under the last,
/// 100 wide; the seed 5 under the radios; and Create Map 5 under it, 260 wide.
const LEFT: f32 = 130.0;
const RIGHT_BOX: f32 = 210.0;
const TOP: f32 = 448.0;
const CAPTION: f32 = 14.0;
const GAP: f32 = 5.0;
const SIDE_WIDTH: f32 = 74.0;
const BOX_HEIGHT: f32 = 19.0;
const RADIOS_LEFT: f32 = 25.0;
const RADIO_WIDTH: f32 = 100.0;
const RADIO_HEIGHT: f32 = 16.0;
const SEED_WIDTH: f32 = 49.0;
const CREATE_WIDTH: f32 = 260.0;
/// Create Map's top: under the second row's box, a pixel lower than 5 under the seed
/// **[port: the original's comes from its font's height]**.
const CREATE_TOP: f32 = 530.0;

/// Elevation File's left (Map Height's right edge, 284, and 15) and its width.
const ELEVATION_LEFT: f32 = RIGHT_BOX + SIDE_WIDTH + 15.0;
const ELEVATION_WIDTH: f32 = 200.0;
/// The number boxes' labels' width and the boxes' (149 and 48, one apart).
const NUMBER_LABEL: f32 = 149.0;
const NUMBER_WIDTH: f32 = 48.0;

const _: () = assert!(ELEVATION_LEFT + NUMBER_LABEL + 1.0 + NUMBER_WIDTH < 800.0, "on the design");

/// Elevation File's caption, and with a file chosen the four labels and number boxes.
fn elevation_controls(choice: &Choice, words: &Words, file: bool, all: &mut Vec<Control>) {
    let word = |at: usize| words.elevation_captions.get(at).map_or("", String::as_str);
    all.push(caption(ELEVATION_LEFT, TOP, ELEVATION_WIDTH, word(0)));
    if !file {
        return;
    }
    // The label's foot is its top and its font's height less one.
    let foot = TOP + CAPTION - 1.0;
    for (at, (_, _, below)) in NUMBERS.iter().enumerate() {
        let top = foot + below;
        all.push(caption(ELEVATION_LEFT, top, NUMBER_LABEL, word(at + 1)));
        let typing = choice.typing_number == Some(at);
        let text = &choice.numbers[at];
        let shown = if typing { format!("{text}_") } else { text.clone() };
        let r = rect(ELEVATION_LEFT + NUMBER_LABEL + 1.0, top, NUMBER_WIDTH, CAPTION);
        let at = u8::try_from(at).expect("four boxes");
        let mut edit = button(r, &shown, Action::MapNumber(at), typing);
        edit.widget = Widget::EditBox;
        all.push(edit);
    }
    assert!(all.len() >= NUMBERS.len() * 2, "a label and a box each");
    assert!(choice.numbers.iter().all(|n| n.len() <= NUMBER_DIGITS), "short numbers");
}

/// The tab's controls.
pub(super) fn controls(choice: &Choice, words: &Words, open: Open, all: &mut Vec<Control>) {
    let word = |at: usize| words.captions.get(at).map_or("", String::as_str);
    for (at, kind) in [Kind::Blank, Kind::Random, Kind::Seed].into_iter().enumerate() {
        #[allow(clippy::cast_precision_loss, reason = "three radios")]
        let y = TOP + at as f32 * (RADIO_HEIGHT + 1.0);
        let r = rect(RADIOS_LEFT, y, RADIO_WIDTH, RADIO_HEIGHT);
        let mut radio = button(r, word(5 + at), Action::MapKind(kind), choice.kind == kind);
        radio.widget = Widget::RadioButton;
        all.push(radio);
    }
    let first_box = TOP + CAPTION + GAP;
    let second = first_box + BOX_HEIGHT + GAP;
    let second_box = second + CAPTION + GAP;
    let across = RIGHT_BOX + SIDE_WIDTH - LEFT;
    let place = |x: f32, y: f32, width: f32| -> Rectangle { rect(x, y, width, BOX_HEIGHT) };
    let mut show = |which: PanelBox, r: Rectangle| {
        boxes::combo((which, r), words.lines(which, choice), open, all);
    };
    if choice.kind == Kind::Blank {
        let file = choice.elevation > 0;
        show(PanelBox::Width, place(LEFT, first_box, SIDE_WIDTH));
        if !file {
            show(PanelBox::Height, place(RIGHT_BOX, first_box, SIDE_WIDTH));
        }
        show(PanelBox::Terrain, place(LEFT, second_box, across));
        show(PanelBox::Elevation, place(ELEVATION_LEFT, first_box, ELEVATION_WIDTH));
        if !file {
            all.push(caption(RIGHT_BOX, TOP, SIDE_WIDTH, word(1)));
        }
        all.push(caption(LEFT, TOP, SIDE_WIDTH, word(0)));
        all.push(caption(LEFT, second, across, word(2)));
        elevation_controls(choice, words, file, all);
    } else {
        show(PanelBox::MapSize, place(LEFT, first_box, across));
        show(PanelBox::MapType, place(LEFT, second_box, across));
        all.push(caption(LEFT, TOP, across, word(4)));
        all.push(caption(LEFT, second, across, word(3)));
        let seed = rect(RADIOS_LEFT + RADIO_HEIGHT + 4.0, 505.0, SEED_WIDTH, CAPTION + 4.0);
        if choice.kind == Kind::Seed {
            let text =
                if choice.typing { format!("{}_", choice.seed) } else { choice.seed.clone() };
            let mut edit = button(seed, &text, Action::MapSeed, choice.typing);
            edit.widget = Widget::EditBox;
            all.push(edit);
        } else {
            all.push(caption(seed.left, seed.top, SEED_WIDTH, &choice.drawn.to_string()));
        }
    }
    let create = rect(RADIOS_LEFT, CREATE_TOP, CREATE_WIDTH, 22.0);
    all.push(button(create, word(8), Action::CreateMap, false));
    if let Some((which, top)) = open.filter(|(which, _)| *which != PanelBox::Owner) {
        boxes::list(words.lines(which, choice), (which, top), all);
    }
    assert!(all.iter().filter(|c| matches!(c.action, Some(Action::MapKind(_)))).count() == 3);
    assert!(choice.kind != Kind::Seed || choice.seed.len() <= SEED_DIGITS, "a short seed");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words() -> Words {
        let terrains = vec![(3, "Grass".to_owned()), (7, "Desert".to_owned())];
        let types = vec!["Continental".to_owned(), "Plains".to_owned()];
        Words::new(&|_| None, terrains, (types, vec!["Hills".to_owned()]))
    }

    /// Each radio shows its own controls (005916ad): Blank the width, height and terrain, the
    /// other two the size and type, with the seed typed for Seed and only shown for Random.
    #[test]
    fn each_radio_shows_its_controls() {
        let words = words();
        let shown = |kind: Kind| {
            let choice = Choice { kind, ..Choice::default() };
            let mut all = Vec::new();
            controls(&choice, &words, None, &mut all);
            all
        };
        let has = |all: &[Control], action: Action| all.iter().any(|c| c.action == Some(action));
        let blank = shown(Kind::Blank);
        assert!(has(&blank, Action::OpenBox(PanelBox::Width)));
        assert!(has(&blank, Action::OpenBox(PanelBox::Terrain)));
        assert!(!has(&blank, Action::OpenBox(PanelBox::MapType)) && !has(&blank, Action::MapSeed));
        let width = blank.iter().find(|c| c.action == Some(Action::OpenBox(PanelBox::Width)));
        assert_eq!(
            width.map(|c| (c.rect.left, c.rect.top, c.text.as_str())),
            Some((130.0, 467.0, "15"))
        );
        let random = shown(Kind::Random);
        assert!(has(&random, Action::OpenBox(PanelBox::MapSize)) && !has(&random, Action::MapSeed));
        let seed = shown(Kind::Seed);
        assert!(has(&seed, Action::MapSeed) && has(&seed, Action::OpenBox(PanelBox::MapType)));
        assert!(!has(&seed, Action::OpenBox(PanelBox::Width)));
    }

    /// The sides are the original's list, a line past it held to its last; a terrain is the line's.
    #[test]
    fn the_boxes_choose_their_lines() {
        let words = words();
        let mut choice = Choice::default();
        assert_eq!(choice.sides(), (15, 15), "the first line of each");
        choose(PanelBox::Width, 24, &mut choice, &words);
        choose(PanelBox::Height, 99, &mut choice, &words);
        choose(PanelBox::Terrain, 1, &mut choice, &words);
        assert_eq!((choice.sides(), words.terrain(&choice)), ((400, 400), 7));
        choose(PanelBox::MapSize, 5, &mut choice, &words);
        assert_eq!(words.lines(PanelBox::MapSize, &choice).0[choice.map_size], "Gigantic");
    }

    /// Seed takes the number typed, six digits at most and 0 for none; Random draws one from 0 to
    /// 1,000,000, the same for one clock, and keeps it to show.
    #[test]
    fn the_seed_is_typed_or_drawn() {
        let mut choice = Choice { kind: Kind::Seed, ..Choice::default() };
        assert_eq!(choice.take_seed(9), 0, "nothing typed");
        for c in "12x34567".chars() {
            choice.type_seed(Some(c));
        }
        assert_eq!(choice.take_seed(9), 123_456);
        choice.type_seed(None);
        assert_eq!(choice.take_seed(9), 12_345);
        choice.kind = Kind::Random;
        let drawn = choice.take_seed(9);
        assert_eq!((choice.drawn, choice.clone().take_seed(9)), (drawn, drawn));
        assert!(drawn <= 1_000_000);
    }
}
