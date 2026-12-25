//! The loading screen (form 23, "Splash Screen", `notes/interface.md` 18): what the original
//! shows while a game loads, a status bar along the bottom with a label above it and, in a
//! game of two or more players, every player's name with a bar of their own.
//!
//! `ShowLoadingScreen_006601d9` (thread message 0x413) resizes the screen to 800 by 600 and
//! pushes form 0x17; thread message 0x40a (`AdvanceLoadingProgress_006620a1`, between a random
//! map's stages) sets the bar and 0x40b (`EEUserInterface::ShowLoadingText` 006629cb) the label
//! from a string, both only while form 0x17 is the current form; 0x443 sets a player's bar
//! (`EEMLoadPercent`, the other players' progress). `EEUIESSEOpen::ProcessEvent` (005d12ac)
//! opens it: the rows of the lobby blocks of kind 1 or 2 (a person, or one who watches) show
//! their name and an empty bar, in the player's colour or white for one who watches.
//!
//! **Port**: the form draws, with its bar and rows ([`draw`]), and [`Display`] shows it in the
//! window while `main::play` builds a game: the window opens first and the bar and its label
//! advance between the build's stages ([`Stage`]), at the percents and with the strings of the
//! original's (`SetUpGameFromFile_004ceb70`, `CreateGame_0052599b`); the steps between, in its
//! `SetUpGame_0052e7c8` and the map's generator 0066b434, the port does not tell apart
//! **[port]**. The rows' backing,
//! background 0x84, shows only with two or more players and ends just under the last one, as
//! `EEUIESSEOpen` (005d12ac) shows it (its `GetBackground(0x84)`, `SetRectangle`, then
//! `SetVisible(players >= 2)`). The "Registered To" and
//! copyright labels (800, 801) take the owner's registration, which the port has none of, so
//! they stay hidden.

use view::layout::Rectangle;

/// The loading form, the size the original forces for it, and its controls by `dbuicontrols`
/// position: the status bar (802), its label (803), and the sixteen name labels (833 on) and
/// status bars (849 on).
pub const FORM: i32 = 23;
pub const SCREEN: (u32, u32) = (800, 600);
pub const STATUS: u32 = 802;
pub const LABEL: u32 = 803;
pub const NAME_FIRST: u32 = 833;
pub const BAR_FIRST: u32 = 849;
pub const PLAYERS_MAX: usize = 16;
const PLAYERS_MAX_U32: u32 = 16;
/// The bars' range (`start_range` 0, `end_range` 100) and the status bar's border in pixels.
pub const RANGE: i32 = 100;
/// The rows' backing background (`EEUIESSEOpen`'s `GetBackground(0x84)`): its record's fill
/// (`dbuiback` 132, black at half opacity), and how far past the last row's name it reaches
/// (`DAT_00825ac4`, 3 pixels).
pub const BACKING: i32 = 0x84;
const BACKING_FILL: (u32, f32) = (0, 0.5);
const BACKING_PAST: f32 = 3.0;
pub const BORDER: f32 = 3.0;

const _: () = assert!(BAR_FIRST == NAME_FIRST + PLAYERS_MAX_U32, "names, then the bars");
const _: () = assert!(PLAYERS_MAX_U32 as usize == PLAYERS_MAX, "one count");

/// The stages of a game's start that the screen tells of: `SetUpGameFromFile_004ceb70`, and
/// `CreateGame_0052599b` for the second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The interface's and the effects' files (0%).
    Media,
    /// The game read or its map made (10%): a random map, else a scenario or a saved game.
    Creating { random_map: bool },
    /// The world set up from it (60%).
    Populating,
    /// The players made (`SetUpGame_0052e7c8`, 70%), under the same label.
    Players,
    /// Ready (100%): waiting for the others where more than one person plays (`+0x2e`).
    Complete { waiting: bool },
}

impl Stage {
    /// The bar's percent.
    pub fn percent(self) -> i32 {
        let percent = match self {
            Stage::Media => 0,
            Stage::Creating { .. } => 10,
            Stage::Populating => 60,
            Stage::Players => 70,
            Stage::Complete { .. } => RANGE,
        };
        assert!((0..=RANGE).contains(&percent), "within the bar");
        percent
    }

    /// The label's string of the language DLL (message 0x40b).
    pub fn string(self) -> u32 {
        let string = match self {
            Stage::Media => 0x7653,
            Stage::Creating { random_map: false } => 0x7654,
            Stage::Creating { random_map: true } => 0x7655,
            Stage::Populating | Stage::Players => 0x7656,
            Stage::Complete { waiting: false } => 0x7658,
            Stage::Complete { waiting: true } => crate::host_lines::LAGGING,
        };
        assert!(string > 0x7652, "one of the loading strings");
        string
    }
}

/// What the screen shows: the bar's percent, the label, and the players' rows.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub percent: i32,
    pub label: String,
    pub players: Vec<Row>,
}

/// A person's row: the name, the bar's colour (`None` for one who watches, white) and the
/// percent.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    pub colour: Option<u32>,
    pub percent: i32,
}

impl Screen {
    /// The screen as the form opens: the bar empty and a row, empty, for each of `players`
    /// (a name and a colour, in slot order; the rows show only with two or more players).
    pub fn open(players: &[(String, Option<u32>)]) -> Screen {
        let rows: Vec<Row> = players
            .iter()
            .take(PLAYERS_MAX)
            .map(|(name, colour)| Row { name: name.clone(), colour: *colour, percent: 0 })
            .collect();
        assert!(rows.len() <= PLAYERS_MAX, "a row a player at most");
        assert!(rows.iter().all(|r| r.percent == 0), "every bar empty");
        Screen { percent: 0, label: String::new(), players: rows }
    }

    /// Message 0x40a: the status bar's value, within its range.
    pub fn advance(&mut self, percent: i32) {
        self.percent = percent.clamp(0, RANGE);
        assert!((0..=RANGE).contains(&self.percent), "within the range");
    }

    /// Message 0x443 for the player in row `row`: that bar's value.
    pub fn advance_player(&mut self, row: usize, percent: i32) {
        if let Some(player) = self.players.get_mut(row) {
            player.percent = percent.clamp(0, RANGE);
            assert!((0..=RANGE).contains(&player.percent), "within the range");
        }
    }

    /// Whether the players' rows show: the game has two or more players.
    pub fn shows_rows(&self) -> bool {
        self.players.len() >= 2
    }
}

/// How much of a bar of `range` pixels a value of `percent` fills.
pub fn filled(percent: i32, range: f32) -> f32 {
    assert!(range >= 0.0, "a bar with a width");
    #[allow(clippy::cast_precision_loss, reason = "a percent")]
    let share = percent.clamp(0, RANGE) as f32 / RANGE as f32;
    assert!((0.0..=1.0).contains(&share), "a share");
    range * share
}

/// A control's rectangle by position on the screen of `size`, from the form's layouts.
pub type Places = std::collections::BTreeMap<u32, view::layout::Layout>;

/// Form 23's controls from the user's `dbuicontrols`; none when it cannot be read.
pub fn places(root: &std::path::Path) -> Places {
    use db::generated::dbuicontrols::{RECORD_BYTES, Row};
    let bytes = std::fs::read(root.join("game/data/db/dbuicontrols.dat")).unwrap_or_default();
    let mut found = Places::new();
    if let Ok(table) = db::Table::parse(&bytes, RECORD_BYTES) {
        for position in 0..table.count().min(1 << 16) {
            let Some(row) = table.record(position).and_then(Row::new) else { continue };
            if row.form_id() == FORM {
                found.insert(position, crate::hud::layout_of_control(&row));
            }
        }
    }
    assert!(found.len() < 1 << 7, "a form's controls");
    found
}

/// Draws the screen over the form drawn in `pixels`: the status bar filled to its percent with
/// the label centred on it, and, with two or more players, each row's name and bar. Returns
/// the bars filled.
pub fn draw(
    form: &crate::hud::Hud,
    places: &Places,
    screen: &Screen,
    pixels: &mut view::interface::Canvas<'_>,
) -> u32 {
    let size = SCREEN;
    let place = |position: u32| places.get(&position).map(|l| form.place_of(l, size));
    let fill =
        |bar: Rectangle, percent: i32, colour: u32, pixels: &mut view::interface::Canvas<'_>| {
            let inner = Rectangle {
                left: bar.left + BORDER,
                top: bar.top + BORDER,
                right: bar.right - BORDER,
                bottom: bar.bottom - BORDER,
            };
            let width = filled(percent, (inner.right - inner.left).max(0.0));
            let share = Rectangle { right: inner.left + width, ..inner };
            view::controls::fill(&mut pixels.frame(size.0, size.1), share, colour);
        };
    let mut bars = 0;
    if let Some(bar) = place(STATUS) {
        // The bar's text colour (150, 0, 0) is the fill's **[likely: the engine's status bar
        // draw is not read]**.
        fill(bar, screen.percent, 0x0096_0000, pixels);
        bars += 1;
    }
    if let Some(at) = place(LABEL) {
        let height = (at.bottom - at.top) * 0.75;
        form.draw_text_in(&screen.label, (at, true), (height, 0x00aa_aaaa), size, pixels);
    }
    if screen.shows_rows() {
        // The backing ends three pixels past the last row's name (005d12ac: the label before
        // the next row's, its rectangle's bottom plus 3).
        let last = u32::try_from(screen.players.len()).expect("sixteen at most") - 1;
        if let (Some(backing), Some(name)) =
            (form.region_place(BACKING, size), place(NAME_FIRST + last))
        {
            let cut = Rectangle { bottom: name.bottom + BACKING_PAST, ..backing };
            crate::hud::solid(&mut pixels.frame(size.0, size.1), cut, BACKING_FILL);
        }
        for (index, row) in screen.players.iter().enumerate() {
            let offset = u32::try_from(index).expect("sixteen at most");
            if let Some(at) = place(NAME_FIRST + offset) {
                let height = (at.bottom - at.top) * 0.75;
                form.draw_text_in(&row.name, (at, false), (height, 0x00ff_ffff), size, pixels);
            }
            if let Some(bar) = place(BAR_FIRST + offset) {
                fill(bar, row.percent, row.colour.unwrap_or(0x00ff_ffff), pixels);
                bars += 1;
            }
        }
    }
    assert!(bars <= 1 + PLAYERS_MAX_U32, "a bar a row and the status bar at most");
    assert!(screen.shows_rows() || bars <= 1, "rows only with players");
    bars
}

/// The loading form ready to show: the form, its controls' places and the screen's state.
pub struct Display {
    form: crate::hud::Hud,
    places: Places,
    pub screen: Screen,
    /// The language DLL, for the label.
    language: Option<Vec<u8>>,
}

impl Display {
    /// The form from the user's data, as it opens for a game of `players` (empty for one whose
    /// players are not known yet); `None` without the data.
    pub fn load(root: &std::path::Path, players: &[(String, Option<u32>)]) -> Option<Display> {
        let form = crate::hud::Hud::load(root, FORM).ok()?;
        let places = places(root);
        let shown = places.contains_key(&STATUS);
        assert!(shown || places.is_empty(), "a bar with the form");
        let language = crate::hud::language(root);
        shown.then(|| Display { form, places, screen: Screen::open(players), language })
    }

    /// The bar and the label of `stage`.
    pub fn reach(&mut self, stage: Stage) {
        self.screen.advance(stage.percent());
        self.screen.label = crate::message_box::string(self.language.as_deref(), stage.string());
        assert_eq!(self.screen.percent, stage.percent(), "the stage's percent");
        assert!(self.language.is_some() || self.screen.label.is_empty(), "no DLL, no label");
    }

    /// The screen drawn at 800 by 600 and set in the middle of a `frame` of black (the original
    /// resizes the screen to 800 by 600; the port keeps its window's size **[port]**).
    pub fn render(&self, frame: (u32, u32)) -> Vec<u32> {
        let (width, height) = SCREEN;
        let mut form = vec![0u32; (width * height) as usize];
        let mut canvas = view::interface::Canvas::new(&mut form);
        self.form.draw(width, height, false, &mut canvas);
        draw(&self.form, &self.places, &self.screen, &mut canvas);
        let mut out = vec![0u32; (frame.0 * frame.1) as usize];
        let (left, top) = (frame.0.saturating_sub(width) / 2, frame.1.saturating_sub(height) / 2);
        for row in 0..height.min(frame.1) {
            let across = width.min(frame.0);
            let source = (row * width) as usize;
            let target = ((top + row) * frame.0 + left) as usize;
            out[target..target + across as usize]
                .copy_from_slice(&form[source..source + across as usize]);
        }
        assert_eq!(out.len() as u64, u64::from(frame.0) * u64::from(frame.1), "a whole frame");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bar advances within its range and a row beyond the players is ignored.
    #[test]
    fn the_bars_stay_within_their_range() {
        let mut screen = Screen::open(&[("A".into(), Some(0x00ff_0000)), ("B".into(), None)]);
        assert!(screen.shows_rows(), "two players");
        screen.advance(40);
        assert_eq!(screen.percent, 40);
        screen.advance(400);
        assert_eq!(screen.percent, RANGE, "no further than the range");
        screen.advance(-5);
        assert_eq!(screen.percent, 0);
        screen.advance_player(1, 70);
        assert_eq!(screen.players[1].percent, 70);
        screen.advance_player(5, 70);
        assert_eq!(screen.players.len(), 2, "no row made");
        assert!(!Screen::open(&[("A".into(), None)]).shows_rows(), "one player has no rows");
        assert_eq!(Screen::open(&vec![("A".into(), None); 20]).players.len(), PLAYERS_MAX);
    }

    /// A value fills its share of the bar, and the form draws its bars, the label and the rows
    /// at 800 by 600 to `game/compare/ui-screens/port-form-23-800.bmp` (git-ignored).
    #[test]
    fn the_loading_form_draws_its_bars() {
        assert!((filled(50, 100.0) - 50.0).abs() < 1e-4);
        assert!(filled(0, 100.0) == 0.0 && (filled(100, 100.0) - 100.0).abs() < 1e-4);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db/dbuiforms.dat").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let form = crate::hud::Hud::load(&root, FORM).unwrap();
        let places = places(&root);
        assert!(places.contains_key(&STATUS) && places.contains_key(&LABEL), "the bar and label");
        assert!(places.contains_key(&(BAR_FIRST + 15)), "sixteen bars");
        let players: Vec<(String, Option<u32>)> =
            vec![("Tyler".into(), Some(0x0030_60ff)), ("Computer".into(), None)];
        let mut screen = Screen::open(&players);
        screen.label = "Loading".into();
        screen.advance(60);
        screen.advance_player(0, 100);
        screen.advance_player(1, 25);
        let (width, height) = SCREEN;
        let mut pixels = vec![0x0040_4040u32; (width * height) as usize];
        let mut canvas = view::interface::Canvas::new(&mut pixels);
        form.draw(width, height, false, &mut canvas);
        let bars = draw(&form, &places, &screen, &mut canvas);
        assert_eq!(bars, 3, "the status bar and two rows");
        let alone = Screen::open(&players[..1]);
        let mut again = vec![0x0040_4040u32; (width * height) as usize];
        let mut canvas = view::interface::Canvas::new(&mut again);
        form.draw(width, height, false, &mut canvas);
        assert_eq!(draw(&form, &places, &alone, &mut canvas), 1, "the status bar alone");
        let bar = form.place_of(&places[&STATUS], SCREEN);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on screen")]
        let at = |x: f32| ((bar.top + 6.0) as u32 * width + x as u32) as usize;
        let inner = bar.right - bar.left - 2.0 * BORDER;
        // The rows' backing darkens the picture beside the names, three pixels past the last
        // row's name and no further, and not at all with one player.
        let name = form.place_of(&places[&(NAME_FIRST + 1)], SCREEN);
        let backing = form.region_place(BACKING, SCREEN).expect("the backing's record");
        assert!(backing.bottom > name.bottom + 20.0, "the record's backing is for sixteen rows");
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on screen")]
        let column = |y: f32| (y as u32 * width + backing.left as u32 + 1) as usize;
        let darker = |y: f32| pixels[column(y)] != again[column(y)];
        assert!(darker(name.bottom + 2.0), "backed past the last name");
        assert!(!darker(name.bottom + 4.0), "and no further");
        let rows = Display::load(&root, &players).expect("the loading form");
        let seen = rows.render((1024, 768));
        assert_eq!(seen.len(), 1024 * 768);
        assert_eq!(seen[0], 0, "black round the 800 by 600");
        assert_eq!(pixels[at(bar.left + BORDER + inner * 0.3)], 0x0096_0000, "filled to 60%");
        assert_ne!(pixels[at(bar.left + BORDER + inner * 0.9)], 0x0096_0000, "empty beyond");
        let directory = root.join("game/compare/ui-screens");
        std::fs::create_dir_all(&directory).unwrap();
        crate::hud::tests::save_bmp(&directory.join("port-form-23-800.bmp"), SCREEN, &pixels);
    }

    /// The stages advance the bar and name themselves from the language DLL, as the original's
    /// game start does: a random map is a world created, a file a game loaded.
    #[test]
    fn the_stages_name_themselves() {
        let stages = [
            (Stage::Media, "Loading Global Media..."),
            (Stage::Creating { random_map: false }, "Loading Game..."),
            (Stage::Creating { random_map: true }, "Creating World..."),
            (Stage::Populating, "Populating World..."),
            (Stage::Players, "Populating World..."),
            (Stage::Complete { waiting: false }, "Loading Complete."),
            (Stage::Complete { waiting: true }, "Waiting for players..."),
        ];
        assert!(stages.windows(2).all(|w| w[0].0.percent() <= w[1].0.percent()), "never back");
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Some(mut display) = Display::load(&root, &[]) else {
            eprintln!("no game data; skipping");
            return;
        };
        assert!(display.screen.label.is_empty(), "nothing said as it opens");
        for (stage, label) in stages {
            display.reach(stage);
            assert_eq!(display.screen.percent, stage.percent());
            if display.language.is_some() {
                assert_eq!(display.screen.label, label, "{stage:?}");
            }
        }
    }

    /// Values at the ends of the integers clamp to the bar, a bar's fill is never past its
    /// width, and the form drawn into a frame of any size (empty, one pixel, smaller than the
    /// form, larger) keeps its frame whole; a root with no data, or with a damaged
    /// `dbuicontrols`, has no places and no display.
    #[test]
    fn odd_values_and_frames() {
        for percent in [i32::MIN, -1, 0, 50, 100, 101, i32::MAX] {
            let share = filled(percent, 200.0);
            assert!((0.0..=200.0).contains(&share), "{percent}: {share}");
            let mut screen = Screen::open(&[("A".into(), None), ("B".into(), None)]);
            screen.advance(percent);
            screen.advance_player(0, percent);
            screen.advance_player(usize::MAX, percent);
            assert!((0..=RANGE).contains(&screen.percent));
            assert!((0..=RANGE).contains(&screen.players[0].percent));
        }
        assert_eq!(filled(50, 0.0), 0.0, "a bar of no width");
        let root = std::env::temp_dir().join(format!("ee-loading-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        assert!(places(&root).is_empty(), "no data");
        assert!(Display::load(&root, &[]).is_none());
        let folder = root.join("game/data/db");
        std::fs::create_dir_all(&folder).unwrap();
        for bytes in [&b""[..], &[0xff; 3], &[7u8; 5000]] {
            std::fs::write(folder.join("dbuicontrols.dat"), bytes).unwrap();
            assert!(places(&root).is_empty(), "a damaged table gives no controls");
        }
        let _ = std::fs::remove_dir_all(&root);
        let game = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if let Some(display) = Display::load(&game, &[("A".into(), None), ("B".into(), None)]) {
            for frame in [(0, 0), (1, 1), (799, 599), (800, 600), (1024, 768), (2000, 10)] {
                let seen = display.render(frame);
                assert_eq!(seen.len() as u64, u64::from(frame.0) * u64::from(frame.1));
            }
        }
    }
}
