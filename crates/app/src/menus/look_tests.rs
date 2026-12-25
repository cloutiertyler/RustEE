//! Every screen of the menus drawn by the main loop's own frame at a 4:3 and a wide size, for
//! laying beside the original's pictures (`notes/interface.md` 19.1). Written only when
//! `UI_LOOK_CAPTURE` names a folder to write into.

use super::{Menus, Outcome};
use platform::{Button, Event};
use std::path::{Path, PathBuf};

/// The sizes the original's own screenshots were asked for at, and a wide one.
const SIZES: [(u32, u32); 2] = [(1024, 768), (1920, 1080)];

struct Look {
    folder: PathBuf,
    size: (u32, u32),
    now: u64,
}

impl Look {
    /// A frame of the menus with `events` and the mouse at `mouse`, as the main loop draws it.
    fn frame(&mut self, menus: &mut Menus, events: &[Event], mouse: (i32, i32)) -> Vec<u32> {
        let mut pixels = vec![0u32; (self.size.0 * self.size.1) as usize];
        let mut canvas = view::interface::Canvas::new(&mut pixels);
        let input = crate::Input { held: &[], mouse, events, turns: crate::hand::Turns::default() };
        self.now += 17;
        assert!(crate::main_menu(menus, (input, self.now), &mut canvas), "the menus go on");
        pixels
    }

    /// The screen showing, saved as `<name>-<width>.bmp`.
    fn save(&mut self, menus: &mut Menus, name: &str) {
        let pixels = self.frame(menus, &[], (-1, -1));
        let path = self.folder.join(format!("{name}-{}.bmp", self.size.0));
        crate::hud::tests::save_bmp(&path, self.size, &pixels);
    }

    /// A click on the middle of the control at `position` (every form stretches with the screen).
    fn click(&mut self, menus: &mut Menus, position: u32) {
        let (x, y) = super::tests::centre_of(position).expect("the control's place");
        let at = |place: i32, side: u32, of: i32| place * side.cast_signed() / of;
        self.click_at(menus, (at(x, self.size.0, 800), at(y, self.size.1, 600)));
    }

    /// A click on line `line` of those showing in the form's list at `position`.
    fn click_line(&mut self, menus: &mut Menus, position: u32, line: u32) {
        let form = menus.form(menus.showing).expect("the form");
        let (place, row) = form.list_rect_of(position, self.size).expect("its list");
        #[allow(clippy::cast_possible_truncation, reason = "a pixel")]
        let at = (place.left as i32 + 40, (place.top + row * (line as f32 + 0.5)) as i32);
        self.click_at(menus, at);
    }

    fn click_at(&mut self, menus: &mut Menus, (x, y): (i32, i32)) {
        let down = [Event::MouseDown { button: Button::Left, x, y }];
        self.frame(menus, &down, (x, y));
        self.frame(menus, &[Event::MouseUp { button: Button::Left, x, y }], (x, y));
    }
}

fn press(menus: &mut Menus, controls: &[u32]) {
    for control in controls {
        assert_eq!(menus.press(*control), Outcome::Stay, "control {control} stays in the menus");
    }
}

/// Each screen reached by its buttons from the main menu.
fn walk(root: &Path, look: &mut Look) {
    let options = look.folder.join("options.txt");
    let _ = std::fs::remove_file(&options);
    let fresh = || Menus::load_with(root, 5, &options).expect("the user's databases");
    let shots: [(&str, &[u32]); 10] = [
        ("main", &[]),
        ("single", &[super::SINGLE_PLAYER]),
        ("setup", &[super::SINGLE_PLAYER, crate::lobby::PLAY_RANDOM_MAP]),
        ("scenarios", &[super::SINGLE_PLAYER, super::PLAY_SCENARIO]),
        ("saved", &[super::SINGLE_PLAYER, super::LOAD_SAVED_GAME]),
        ("campaigns", &[super::SINGLE_PLAYER, super::PLAY_CAMPAIGN]),
        ("campaign", &[super::SINGLE_PLAYER, super::PLAY_CAMPAIGN, GREEK_CAMPAIGN]),
        ("learning", &[super::SINGLE_PLAYER, super::LEARNING_CAMPAIGN]),
        ("tools", &[crate::campaign_editor_screen::GAME_TOOLS]),
        (
            "campaign-editor",
            &[
                crate::campaign_editor_screen::GAME_TOOLS,
                crate::campaign_editor_screen::TOOLS_CAMPAIGN_EDITOR,
            ],
        ),
    ];
    for (name, controls) in shots {
        let mut menus = fresh();
        press(&mut menus, controls);
        look.save(&mut menus, name);
    }
    let mut menus = fresh();
    press(&mut menus, &[super::GAME_SETTINGS]);
    look.save(&mut menus, "settings");
    for (name, tab) in SETTINGS_TABS {
        look.click(&mut menus, tab);
        look.save(&mut menus, name);
    }
    press(&mut menus, &[crate::preferences::RESTORE_DEFAULTS]);
    look.save(&mut menus, "settings-question");
    let mut menus = fresh();
    press(&mut menus, &[crate::campaign_editor_screen::GAME_TOOLS]);
    for (name, control) in [
        ("builder", super::civ::CIVILIZATION_BUILDER),
        ("builder-name", crate::civ_builder::RENAME_BUTTON),
    ] {
        press(&mut menus, &[control]);
        look.save(&mut menus, name);
    }
    press(&mut menus, &[crate::civ_builder::NAME_CANCEL]);
    for _ in 0..5 {
        look.click_line(&mut menus, crate::civ_builder::AVAILABLE_LIST, 1);
    }
    look.save(&mut menus, "builder-bought");
    press(&mut menus, &[crate::civ_builder::LOAD_BUTTON]);
    look.save(&mut menus, "builder-load");
    // The chooser a game opens, with Great Britain chosen as the original's picture has it.
    let mut menus = fresh();
    assert!(menus.open_predefined(), "the premade civilizations");
    look.click_line(&mut menus, crate::predefined_civ::LIST, 17);
    look.save(&mut menus, "chooser");
}

/// The briefing of the scenario the original's picture shows, drawn as the main loop draws it:
/// the map behind the page, the page's title and its text from the top.
fn briefing(root: &Path, look: &Look) {
    use crate::hud::{BRIEFING_FORM, BRIEFING_PAGE_TITLES, BRIEFING_TITLE, Hud};
    let path = root.join("game/campaigns/EETheGermans/scenarios/een1ve1s_operation 'sea lion'.scn");
    if !path.exists() {
        return;
    }
    let path = path.to_str().expect("a plain path");
    let (_, _, (_, story)) = crate::sim::Sim::for_scenario(root, Some(path)).unwrap();
    let form = Hud::load(root, BRIEFING_FORM).unwrap();
    let mut pixels = vec![0u32; (look.size.0 * look.size.1) as usize];
    let mut canvas = view::interface::Canvas::new(&mut pixels);
    form.hide_captions(&crate::briefing::hidden(&story, &crate::briefing::Briefing::default()));
    let map = story.map.as_ref().map(crate::campaign_screen::Picture::view);
    form.draw_over(look.size.0, look.size.1, (false, map), &mut canvas);
    let word = crate::message_box::string(form.strings(), BRIEFING_PAGE_TITLES[0]);
    form.draw_captions_with(look.size, &mut canvas, &[(BRIEFING_TITLE, word.as_str())]);
    let (count, page) = form.text_area_lines(&story.pages[0], look.size).expect("its text");
    let lines = view::controls::ListBox::new(count, page);
    form.draw_text_area_from(&story.pages[0], Some((&lines, None)), look.size, &mut canvas);
    let path = look.folder.join(format!("briefing-{}.bmp", look.size.0));
    crate::hud::tests::save_bmp(&path, look.size, &pixels);
}

/// The Greek campaign's button.
const GREEK_CAMPAIGN: u32 = 398;

/// The settings screen's tabs.
const SETTINGS_TABS: [(&str, u32); 3] =
    [("settings-146", 146), ("settings-147", 147), ("settings-148", 148)];

#[test]
fn every_menu_screen_is_drawn_for_the_side_by_side() {
    let Some(folder) = std::env::var_os("UI_LOOK_CAPTURE").map(PathBuf::from) else { return };
    let root = super::tests::root();
    assert!(root.join("game/data/db/dbuiforms.dat").exists(), "the user's databases");
    std::fs::create_dir_all(&folder).unwrap();
    for size in SIZES {
        crate::display::set_frame(size);
        let mut look = Look { folder: folder.clone(), size, now: 0 };
        walk(&root, &mut look);
        briefing(&root, &look);
    }
}
