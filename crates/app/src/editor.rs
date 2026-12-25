//! The scenario editor in the window (`empire-earth --edit SCENARIO`): the scenario's map and
//! units, steered as in play, under the original's editor panel with its seven tabs (Map,
//! Elevation, Terrain, Units, Triggers, Players, Story/Instructions; `panel`), and saved beside
//! the original.
//!
//! The panel's controls drive the tools (`tools`). On the map: in the Terrain tab the left
//! button paints the chosen terrain with the chosen brush, and keeps painting along the mouse's
//! path while held; in the Elevation tab it dabs the elevation brush (`scenario::elevation`) at
//! the chosen level, land or sea, the same way; in the Units tab a click chooses the
//! unit under it, which Move, Copy, Delete and Rotate then act on. The right button (`right_button`)
//! deletes the unit clicked or turns the chosen ones in the Units tab, and pulls the ground up
//! and down in the Elevation tab. The Map tab writes a new blank map of the size and terrain chosen; the
//! Players tab sets each player's name, starting epoch and stockpiles, the pairs' stances and the
//! game's options (`player_pages`, `diplomacy_page`, `techs_page`);
//! the Triggers tab adds, removes, orders and edits the triggers and their conditions, effects,
//! objects and areas (`triggers`, `trigger_form`), written back in the original's format; the
//! Story tab edits the scenario's seven texts, and exports and imports them (`story_page`). Undo
//! and redo step through whole states of the scenario.
//!
//! The original's keys (`toolbar::hotkey`): `;` quick saves and `/` quick loads, Control with S
//! saves the triggers alone and with L loads them, and while the units tab shows its player box
//! `1` to `8` (with Alt, 9 to 16) choose the player. `[` and `]` held zoom
//! (`scene::steer`), and Tab steps the see-through modes (`see_through`). The port's own, as
//! before the panel: `<` and `>` the level (−24 to 40),
//! `w` steps hills, cliffs and cliff paths; `m` moves a unit (the next left click picks the unit under
//! the mouse, the one after puts it there; `moving`), `x` removes the unit under the next left
//! click (`scenario::players::remove_unit`), `a` adds a
//! unit (the next left click picks the unit to copy, the one after puts a new one there;
//! `scenario::players::add_unit`); `1` to `7` choose a tab, `z` undoes and `y` redoes. `p`
//! plays the scenario as it stands (a game of its own, started from the editor, whose options
//! form says Return to Editor: [`test_play`]); `s`
//! opens the save screen over the scenarios (`crate::editor_save`), whose Save writes the file
//! with every chunk packed as the game packs them (`scenario::write_packed`); Escape cancels a move, removal, addition or renaming under way,
//! as the game's Escape cancels its mode; Command-Q or closing the window leaves.

mod ai_ranges;
mod boxes;
mod cargo;
mod civ_tool;
mod civilizations;
mod combos;
mod computer_seats;
mod diplomacy_page;
mod exchange;
mod ground;
mod height_file;
mod history;
mod live;
mod map_page;
mod map_view;
mod marks;
mod moving;
mod notice;
mod object_name;
mod panel;
mod placing;
pub(crate) use placing::building_class;
mod player_pages;
mod random;
mod right_button;
mod see_through;
mod selection;
mod status_box;
mod story_page;
mod techs_page;
mod terrain_list;
mod toolbar;
mod tools;
#[cfg(test)]
mod tools_tests;
mod trigger_file;
mod trigger_form;
mod trigger_remap;
pub(crate) mod triggers;
mod units;
mod units_page;
mod walls;

use crate::editor_camera::drive;
use crate::editor_save::{Asked, Saving};
use crate::preferences::Preferences;
use crate::screenshots::{Keys, Shot};
use crate::timing::Timings;
use crate::{Input, event_loop, scene, select, steer};
use boxes::PanelBox;
use panel::{Action, Tab};
use platform::{Button, Event, KEY_BACKSPACE, KEY_DELETE, KEY_ESCAPE, KEY_RETURN, KEY_SHIFT};
use scenario::elevation::{LEVEL_MAX, LEVEL_MIN, Mode};
use std::path::Path;

/// How near a tile a unit must stand for a test to find it there, in tiles.
#[cfg(test)]
const PICK_TILES: f32 = 2.0;
/// What the mouse does: the tab, the terrain painted, the level the brush raises to, the
/// brush's size, and the unit edits under way (armed, then the unit picked: the one moved by its
/// id, the one copied by its place in the drawn units).
#[derive(Clone, Debug)]
struct Brush {
    tab: Tab,
    terrain: u8,
    /// The terrain colour chosen, a terrain type (`EESEUITerrainColorLB`), or none: the
    /// terrain's own type (`EEUIFSETerrainPaint` 0059b234 falls back to terrain `+0x68`).
    colour: Option<u32>,
    level: i32,
    /// Paint Cliffs' own level (`panel::CLIFF_LEVELS`), which has its own slider.
    cliff_level: i32,
    mode: Mode,
    /// The brush size, an index into `tools::BRUSH_RADII` (Tiny, checked at the start).
    size: usize,
    moving: Option<Option<u32>>,
    /// The unit last clicked and when, for a double click (`moving::picks_up`).
    clicked: Option<(u32, platform::Clock)>,
    /// Whether the next left click removes a unit.
    removing: bool,
    /// The unit addition under way: armed, then the unit to copy picked.
    adding: Option<Option<usize>>,
    /// The units chosen in the units tab (`selection`).
    selection: selection::Selection,
    /// The cargo list's chosen line (`cargo`; none chosen reads as the first).
    cargo_chosen: usize,
    /// Whether Shift is held: clicks and lassos add to the selection, Delete deletes all of it.
    shift: bool,
    /// The terrain grid's number, shown when not 0 (`view::terrain_grid::stepped`).
    grid: u32,
    /// Where the left button went down on the map in the units tab or on the object page, for a
    /// lasso, and whether the mouse has since moved as far as a drag must
    /// (`EEUICSelectUnits`' `+0xd1`).
    lasso: Option<(i32, i32)>,
    dragging: bool,
    /// What the right button holds on the map (`right_button`).
    right: right_button::Held,
    /// Whether the space bar is held, which makes the elevation brush take the level under it
    /// (`EEUIFSEPaintElevation::CreateAction` 0059428d, key 0x39).
    sampling: bool,
    /// The area being drawn on the map while the left button is held on the area page
    /// (`trigger_form::AreaPick`).
    pick_area: Option<trigger_form::AreaPick>,
    /// A tile for the camera to look at, set by the area page's camera button and taken by the
    /// frame.
    camera_to: Option<CameraTo>,
    /// The placement ghost last found: for which owner, class, tile and scenario state
    /// (`undo`'s length), and what it was (`Editing::ghost`).
    ghost: Option<(GhostKey, Option<placing::Ghost>)>,
    /// The gate placement's three ghosts last found, for the same key (`Editing::gate_ghosts`).
    gate_ghosts: Option<(GhostKey, Vec<scene::Placed>)>,
    /// Whether the level slider's thumb is held: the pointer then sets the level.
    dragging_level: bool,
    /// The first line each of the terrain tab's lists shows.
    tops: terrain_list::Tops,
    /// The terrain tab's paint type: the Bulldozer (string 0x501e) rather than Terrain (0x501c).
    bulldozer: bool,
    /// The rotation's facing, an index into `scenario::facing::ANGLES`.
    facing: u32,
    /// The player the players tab shows.
    player: u32,
    player_page: player_pages::Page,
    tech: techs_page::Choice,
    /// The map tab's choices, and the panel's combo box whose list is open.
    map: map_page::Choice,
    open: boxes::Open,
    /// The box being typed into on the players tab, and its row for all players.
    typed: player_pages::Typed,
    template: tools::PlayerRow,
    /// The triggers tab's page, picks and typing.
    trigger: trigger_form::Choice,
    /// The story tab's box being typed into, open list, file lists and message.
    story: story_page::Choice,
    /// While the left button is held for a stroke, the last tile under the mouse, or none when
    /// it was off the map.
    stroke: Option<Option<(u32, u32)>>,
    /// The player last placed for, whom the Players radio goes back to, and whether the mouse was
    /// last on the units tab's column.
    last_player: u8,
    over_column: bool,
    /// The units tab's unit list: the owner the units are placed for, the filter and the
    /// line chosen (`placing`), and the class waiting to be placed, if armed.
    owner: u8,
    filter: u8,
    /// The unit list's sort mode (`EESEUnit::GetSortMode`), 0 to 2.
    sort: u8,
    unit_line: usize,
    placing: Option<u16>,
    /// What the class armed starts (`placing::Builder`), and a wall's start once its first
    /// click is in (`EEUIBuildWall::Update` 0063fe56, state 1).
    builder: placing::Builder,
    wall_start: Option<(u32, u32)>,
    /// Save or Load was pressed: its screen opens over the next frame (`crate::editor_save`).
    asked: Asked,
    /// Exit was pressed: its question is asked over the next frame (`toolbar::Asking`).
    exit_asked: bool,
    /// The Civilization Builder's button was pressed (`civ_tool`).
    builder_asked: bool,
    /// Whether Hide UI hides the trigger screen; showing the tab shows it again.
    hidden: bool,
    /// The tech page's button held, and the editor's clock in milliseconds.
    tech_held: Option<techs_page::Held>,
    now: u64,
    /// What Tab has stepped to showing through (`see_through`).
    tabbed: see_through::Tabbed,
    /// Control and Alt held, for the hotkeys.
    modifiers: (bool, bool),
    /// The button held down on a stat of the units tab's status box, and the stat.
    stat_pressed: Option<(Button, u8)>,
}

/// What a placement ghost was found for: the owner, the class, the tile and the scenario's
/// state (the history's length), so a ghost is looked for again only when one of them changes.
type GhostKey = (u8, u16, (u32, u32), usize);

/// The scenario being edited: its map, its players chunk, its units as drawn with their ids,
/// the file the save rewrites, the states undo and redo step through, and what the triggers
/// and story tabs show.
struct Editing {
    world: scene::World,
    players: Vec<u8>,
    placed: Vec<scene::Placed>,
    ids: Vec<u32>,
    base: Vec<u8>,
    /// The scenario chunk (kind 6) being edited, unpacked, if the file has one at the version
    /// read; `triggers_locked` when it has one at another version, which is kept as it is.
    triggers: Option<Vec<u8>>,
    triggers_locked: bool,
    /// The point the camera looks at, which the file keeps; none until a frame is drawn.
    looking: Option<(f32, f32, f32)>,
    undo: Vec<tools::Snapshot>,
    redo: Vec<tools::Snapshot>,
    /// The state the last quick save kept (`EEAQuickSaveLoad`, `trigger_file`).
    quick: Option<tools::Snapshot>,
    /// Whether the rotation turns each class, and whether it has room for others, by
    /// `dbobjects` position (`units`).
    kinds: Vec<(bool, bool)>,
    /// The tiles' classes as the game holds them, which the file does not keep (`ground`);
    /// each terrain's class; the cliff sets (`dbcliffterrain`), if the table loaded.
    classes: Vec<u8>,
    terrain_classes: Vec<u8>,
    /// Whether a building put down levelled the ground since the map was last drawn.
    levelled: bool,
    cliff_sets: Option<game::cliffs::CliffSets>,
    /// The game's world under the editor (`live`).
    live: live::Live,
    /// The map's view under the panel (`map_view`), through which every click on the map is
    /// read; the frame's view, set as each frame starts.
    view: map_view::View,
}

/// The words the panel shows: the tabs' captions, and each terrain's name.
struct Words {
    captions: [String; 7],
    /// The elevation tab's two caption lines (strings 0x4e32 and 0x4e33).
    raise_lower: [String; 2],
    /// The terrain tab's captions: its two radios and its lists' labels (strings 0x501c, 0x501e,
    /// 0x501f and 0x503e).
    terrain_captions: [String; 4],
    /// The object page's default name words: strings 0x32c9 and 0x5033.
    object_words: [String; 2],
    /// The triggers tab's five pages (strings 0x765b to 0x765f).
    pages: [String; 5],
    terrains: Vec<String>,
    /// The terrain colour list: the terrain types it shows (`show_in_editor`), with names.
    colours: Vec<(u32, String)>,
    /// Each `dbobjects` class's name (its `name_string_id`, class `+0x560`), by class.
    class_names: Vec<String>,
    /// The units tab's unit list (`placing`).
    units: Vec<placing::Listed>,
    /// The map tab's words (`map_page`) and the units tab's captions (`units_page`).
    map: map_page::Words,
    unit_captions: Vec<String>,
    hide_ui: String,
    /// The icon buttons' tips.
    tips: Vec<(Action, String)>,
    /// The wall techs (`dbtechtree` kind 6), whose classes draw walls (`placing::Builder`).
    wall_techs: std::collections::BTreeSet<i32>,
    /// The tech combo lists of the trigger forms (`combos`).
    techs: combos::TechLists,
    /// The players tab's tech tree page (`techs_page`).
    tech_page: techs_page::Techs,
    /// The listed terrains sorted by name, the terrain list's order (`terrain_list::sorted`).
    sorted: Vec<u8>,
    /// The story tab's captions and messages (`story_page`).
    story: story_page::Words,
    /// The diplomacy page's strings and range (`diplomacy_page`).
    diplomacy: diplomacy_page::Words,
    /// The premade civilizations the players tab gives a player (`civilizations`).
    civilizations: Vec<civilizations::Choice>,
    /// The players' colours (`dbcolortable`), which the colour button goes through.
    player_colors: Vec<[f32; 3]>,
    /// The lines of the players tab's combo boxes.
    player_lists: player_pages::Lists,
    /// What follows a gate's name in the status box: locked, and not (`crate::panel`).
    locks: [String; 2],
}

/// The unit list box's lines in view: each one's place in the list and its text
/// (`placing::window`).
fn unit_rows(brush: &Brush, words: &Words) -> Vec<(usize, String)> {
    let shown = placing::shown(&words.units, brush.owner, brush.filter, brush.sort);
    let rows: Vec<(usize, String)> =
        placing::window(shown.len(), brush.unit_line, units_page::ROWS)
            .map(|at| (at, shown[at].line(brush.sort)))
            .collect();
    assert!(rows.len() <= units_page::ROWS, "no more rows than the box has");
    rows
}

/// The list refilled by a new owner, filter or sort: the first line chosen, and the placement
/// under way, if any, started again on it (`RestartPlacement` 0058bd07).
fn refill(brush: &mut Brush, words: &Words) {
    let was_placing = brush.placing.is_some();
    brush.unit_line = 0;
    brush.placing = None;
    if was_placing {
        start_placement(brush, words);
    }
    assert!(brush.unit_line == 0, "the first line chosen");
    assert!(was_placing || brush.placing.is_none(), "nothing armed that was not");
}

/// Arms the unit list's chosen class for placing (`EESEUnit::StartPlacement_0058c025`, which
/// the list's activation, its Enter key and the owner, layer and sort changes run).
fn start_placement(brush: &mut Brush, words: &Words) {
    let shown = placing::shown(&words.units, brush.owner, brush.filter, brush.sort);
    let line = shown.get(brush.unit_line);
    brush.placing = line.map(|l| l.class);
    brush.builder = line.map_or(placing::Builder::Unit, |l| l.builder(&words.wall_techs));
    brush.wall_start = None;
    assert!(brush.placing.is_some() == line.is_some(), "armed with the line's class");
}

/// The classes the editor may place: those it lists and those any terrain's objects are.
fn placeable(root: &Path) -> Vec<u16> {
    let objects = std::fs::read(root.join("game/data/db/dbobjects.dat")).unwrap_or_default();
    let listed = placing::unit_list(&objects, &|_| String::new());
    let mut classes: Vec<u16> = listed.iter().map(|l| l.class).collect();
    classes.extend(live::Live::new(root, Default::default(), Default::default()).object_classes());
    assert!(classes.len() >= listed.len(), "the listed ones at least");
    assert!(listed.len() < 1 << 16, "classes of the table");
    classes
}

/// The story tab's message over the editor for this frame (`notice`): what it leaves of the
/// input, its question's Yes done.
fn answered<'a>(
    notices: &mut notice::Notices,
    input: Input<'a>,
    (editing, brush): (&mut Editing, &mut Brush),
    words: &Words,
) -> Input<'a> {
    let (left, question) = notices.frame(&mut brush.story.notice, input);
    if let Some(question) = question {
        editing.answer_story(question, &mut brush.story, &words.story);
        assert!(brush.story.notice.is_some(), "it says how it went");
    }
    assert!(left.events.len() <= input.events.len(), "none added");
    left
}

/// The camera over the file at `path` as the editor opens it: where the file's own camera chunk
/// looks (`EEWorld::SetUpGame_0052e7c8`, `crate::camera_start`), or the map's middle.
fn opening_camera(path: &str, map: &rts_engine::map::Map<'_>) -> view::scene::Camera {
    #[allow(clippy::cast_precision_loss, reason = "a small map")]
    let side = map.side() as f32;
    let file = std::fs::read(path).unwrap_or_default();
    let opens = crate::camera_start::of_file(&file, 1, false);
    let (x, y) = opens.unwrap_or(crate::camera_start::Start::Middle).point(side);
    assert!(x <= side && y <= side, "a point of the map");
    assert!(x >= 0.0 && y >= 0.0, "not before its first tile");
    view::scene::Camera::editor((x, y), map.height_at(x, y).unwrap_or(0.0))
}

/// What a control asks the camera to show (`EEACenterCamera`, made by 00560179 and 00401fa1).
#[derive(Clone, Copy, Debug, PartialEq)]
enum CameraTo {
    /// A point of the map, the zoom and the turn kept.
    Point((f32, f32)),
    /// A cinematic camera object's own view, from where it stands (`Editing::camera_view`).
    View(view::cinematic::Pose),
}

/// Moves the camera to `to` when a control asked for it, keeps the frame's eye above the ground
/// (`KeepAboveGround_0051cc45`), and notes where it looks, which a save keeps ([`packed_file`]).
/// After a camera object's view the zoom is the nearest, 0, and the mode the isometric one again
/// (00401e3f), so the turn stays until the camera is turned back.
fn look_at((camera, editing): (&mut view::scene::Camera, &mut Editing), to: Option<CameraTo>) {
    let Ok(map) = editing.world.map() else { return };
    match to {
        Some(CameraTo::Point((x, y))) => {
            camera.look_at((x, y), map.height_at(x, y).unwrap_or(0.0));
        }
        Some(CameraTo::View(pose)) => {
            camera.target = (pose.focus[0], pose.focus[1], pose.focus[2]);
            (camera.yaw, camera.pitch) = (pose.yaw, pose.pitch);
            camera.set_zoom_mode(view::scene::ZoomMode::Isometric);
            camera.zoom_to(0.0);
        }
        None => {}
    }
    crate::keep_above(camera, &map, false);
    editing.looking = Some(camera.target);
    assert!(camera.target.0.is_finite() && camera.target.1.is_finite(), "a point");
}

impl Editing {
    /// Sets the map's view for the tab `brush` shows on a frame of `size` (`map_view`), which
    /// every click on the map is then read through; the view.
    fn reframe(&mut self, brush: &Brush, size: (u32, u32)) -> map_view::View {
        self.view = map_view::View::of(brush.shown_tab(), size);
        assert!(self.view.size().0 <= size.0, "inside the frame across");
        assert!(self.view.size().1 <= size.1, "inside the frame down");
        self.view
    }
}

/// The units the panel's map preview shows: placed, their owners' colours, the terrain colours.
type PreviewUnits<'a> = (&'a [scene::Placed], &'a [[f32; 3]], &'a [[u8; 3]]);

/// The panel's map preview, on the tabs that show it: not over the full tabs or the trigger
/// screen.
fn draw_preview(
    tab: Tab,
    (map, units): (&rts_engine::map::Map<'_>, PreviewUnits<'_>),
    camera: &view::scene::Camera,
    (size, pixels): ((u32, u32), &mut [u32]),
) {
    assert_eq!(pixels.len(), (size.0 * size.1) as usize, "a whole frame");
    if !tab.covers() && tab != Tab::Triggers {
        panel::draw_preview(map, units, camera, size, pixels);
    }
}

/// Opens the editor on the scenario at `path`.
pub(crate) fn run(options: &crate::Options, path: &str) -> Result<String, String> {
    let here = Path::new(".");
    let world = scene::World::load(here, path)?;
    // The editor may place any class it lists and any terrain's objects, so their models load.
    let units = scene::Units::from_path_with(here, path, &placeable(here))?;
    let models = scene::models_of(&units);
    let image_levels = scene::image_level_textures(&units);
    let images = scene::textures_of(&units, &image_levels);
    let base_models = scene::Models::of(&models, &images, Some(&units));
    let mut editing = Editing::open(world, &units, (here, path))?;
    let colours = editing.world.colours.clone();
    let loaded = scene::Textures::load(here, &editing.world);
    let levels = loaded.level_textures();
    let textures = loaded.textures(&levels);
    let sets = loaded.sets(&textures);
    let (shading, water) = crate::shading_and_water(Some(&editing.world));
    let mut frame =
        scene::Frame::with_water(crate::display::frame().0, crate::display::frame().1, water);
    #[allow(clippy::cast_precision_loss, reason = "a small map")]
    let mut side = editing.world.map()?.side() as f32;
    let mut camera = opening_camera(path, &editing.world.map()?);
    camera.fog_depth = crate::fog_deep(options, &Preferences::load(here));
    editing.live.points = crate::focus_points::FocusPoints::load(Some(&units), &models);
    let mut tints = scene::tints(&editing.world.map()?, &shading);
    let (mut words, look) = (Words::load(here, colours.len()), panel::Look::load(here));
    let mut brush = Brush::new(&editing, &words);
    let (started, mut last_mouse) = (crate::session::clock(), (-1, -1));
    let (mut saving, mut notices) = (Saving::over(path), notice::Notices::new(here));
    let (mut leaving, mut civ) = (Leaving::default(), civ_tool::Overlay::default());
    let (settings, mut pictures) = (Preferences::load(here).scroll_settings(), Keys::default());
    let (mut drawn, mut marks) = (Vec::new(), marks::Marks::new(&units, &models));
    let clicks = status_box::click_sounds(here);
    let bank = crate::speaker::bank(here, clicks.iter().map(|(_, name)| name.as_str()));
    let mut speaker = crate::speaker::Speaker::new(&bank, options.muted());
    speaker.set_volume_percent(u32::try_from(Preferences::load(here).sound).unwrap_or(100));
    let mut glide = crate::zoom_glide::ZoomGlide::default();
    let mut last_frame = started.elapsed();
    let mut draw_frame = |input: Input<'_>, _frames: u64, pixels: &mut [u32], _: &mut Timings| {
        // F9 over the editor's form asks as over a game's (`EEPostF9Key` 006632e9).
        let shot = pictures.asked(input.events, true);
        let input = civ.frame((here, core::mem::take(&mut brush.builder_asked)), input);
        leaving.open(here, core::mem::take(&mut brush.exit_asked));
        let input = leaving.frame(input, &mut brush.asked);
        let asked = (here, core::mem::take(&mut brush.asked));
        let input = saving.frame(asked, input, &|to| save_to(&editing, to));
        if leaving.after(&mut saving) {
            return None;
        }
        let input = answered(&mut notices, input, (&mut editing, &mut brush), &words);
        let ground = editing.world.map().ok();
        let limits = crate::scroll::Limits { side, map: ground.as_ref() };
        let (shown, now) = (camera, started.elapsed());
        steer(&mut camera, input, &limits, settings);
        // A scroll and a zoom glide in the isometric mode, which the editor opens in.
        glide.follow(&mut camera, &shown, ((now - last_frame).as_secs_f32(), false));
        last_frame = now;
        let keys = (input.events, input.held, input.mouse);
        let turned =
            crate::kept_options::in_editor((here, options.headless()), &mut camera, |camera| {
                drive(camera, keys, &mut last_mouse)
            });
        if turned {
            glide = crate::zoom_glide::ZoomGlide::default();
        }
        frame.set_clock(started.elapsed());
        let (size, mut changed) = (crate::display::frame(), false);
        editing.reframe(&brush, size);
        repeat_tech(&mut editing, &mut brush, (&words, input.events), started.elapsed());
        for event in input.events {
            changed |= handle(event, &mut editing, &mut brush, (&camera, &words, path));
        }
        for asked in editing.live.sounds.drain(..) {
            if let Some((_, name)) = clicks.iter().find(|(position, _)| *position == asked) {
                speaker.play(name);
            }
        }
        speaker.pump();
        if brush.camera_to.is_some() {
            glide = crate::zoom_glide::ZoomGlide::default();
        }
        look_at((&mut camera, &mut editing), brush.camera_to.take());
        if changed {
            if let Some(now) = map_changed(&mut editing, &mut side, &mut camera, &shading) {
                tints = now;
            }
        }
        let controls = editing.controls(&brush, &words);
        let pointer = panel::to_design(input.mouse, size);
        let tip = toolbar::tip(&controls, &words.tips, pointer)
            .or_else(|| status_box::tip(editing.live.status.as_ref(), pointer));
        let (drawn_tab, view) = (brush.shown_tab(), editing.reframe(&brush, size));
        let (ghost_models, gate_ghosts) =
            all_ghosts(&mut editing, &mut brush, &camera, (input.mouse, size));
        follow_area(&mut editing, &mut brush, &camera, input.mouse);
        marks.find(&mut editing, &brush, (&camera, input.mouse));
        editing.refresh_status(&brush);
        let preview = find_brush_preview(&mut editing, &brush, &camera, (input.mouse, size));
        let highlights: Vec<view::highlight::Highlight> =
            highlight(&mut editing, &brush, &camera, (input.mouse, size)).into_iter().collect();
        brush.tabbed.look(&mut editing, (&units.trees_of, brush.owner));
        let Ok(map) = editing.world.map() else { return None };
        let drawn_before = editing.placed.len();
        editing.placed.extend(ghost_models);
        let seen = brush.tabbed.dress(&editing.placed, &editing.ids);
        let (placed, highlights, grid) = (&seen[..], &highlights, brush.grid != 0);
        let rings = &marks.rings[..];
        let shown = scene::Models { placed, highlights, grid, rings, ..base_models };
        let looks = (&sets[..], Some(&shown));
        view.draw(&mut frame, &mut drawn, |f, d| {
            f.draw(&map, (&colours, &tints), looks, &camera, view.size(), d)
        });
        let map_looks = (&colours[..], looks, (water, started.elapsed()));
        crate::screenshots::save_map(here, shot, (&map, side), map_looks, (None, 0, &tints));
        editing.placed.truncate(drawn_before);
        draw_ghosts((&brush, preview, &gate_ghosts), (&map, &camera), (view.size(), &mut drawn));
        marks.draw((view, &brush), (&camera, input.mouse), size, &mut drawn);
        view.show(&drawn, size, pixels);
        crate::screenshots::save_if(here, shot, Shot::Bare, pixels);
        let status = editing.live.status.as_ref().filter(|_| drawn_tab == Tab::Units);
        let status = status.map(|status| (status, status_box::held(status, &brush, pointer)));
        let drawn = (drawn_tab, &controls[..], tip);
        draw_panel((&look, &words), drawn, (brush.facing, status), size, pixels);
        let units = (&editing.placed[..editing.ids.len()], base_models.colours, &colours[..]);
        draw_preview(drawn_tab, (&map, units), &camera, (size, pixels));
        notices.draw(size, pixels);
        saving.draw(size, pixels);
        leaving.draw(size, pixels);
        civ_frame(&mut civ, (&mut editing, &mut words), (here, input.mouse, &started), pixels);
        crate::screenshots::save_if(here, shot, Shot::Shown, pixels);
        Some(crate::display::Situation::default())
    };
    assert!(options.edit.is_some(), "the editor was asked for");
    // The editor draws in software.
    let renderer = crate::preferences::Renderer::Software;
    let window = crate::open_window(options)?;
    let report = event_loop(options, window, &mut draw_frame, (false, renderer))?;
    crate::kept_options::editor_closed(&Preferences::load(here));
    leaving.go();
    assert!(!report.is_empty(), "the loop reports");
    Ok(report)
}

/// The builder over the editor drawn with the frame's events (`civ_tool`); a civilization it
/// saved is given again to the players who use it, and the players tab's list read again.
fn civ_frame(
    civ: &mut civ_tool::Overlay,
    (editing, words): (&mut Editing, &mut Words),
    (root, mouse, started): (&Path, (i32, i32), &platform::Clock),
    pixels: &mut [u32],
) {
    let now = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let size = crate::display::frame();
    let Some(saved) = civ.draw((mouse, now), size, pixels) else { return };
    let file = saved.as_path();
    words.civilizations = civilizations::load(root, crate::campaign_progress::PLAYER);
    let given = civilizations::of_file(root, file)
        .map_or(0, |choice| editing.reset_civilizations(file, &choice));
    assert!(given <= 16, "a player at most each");
    assert!(file.extension().is_some(), "a civilization's file");
}

/// Draws the panel of the tab shown with its controls, the rotation's arrow for `facing`, the
/// status box of the unit chosen and the tip of the button under the mouse.
fn draw_panel(
    (look, words): (&panel::Look, &Words),
    (tab, controls, tip): (Tab, &[panel::Control], Option<panel::Control>),
    (facing, status): (u32, Option<(&status_box::Status, Option<u8>)>),
    size: (u32, u32),
    pixels: &mut [u32],
) {
    assert!(status.is_none() || tab == Tab::Units, "the box is the units tab's");
    assert!(facing < 8, "one of eight facings");
    panel::draw(look, tab, controls, size, pixels);
    panel::draw_arrow(look, (controls, facing), size, pixels);
    let (name, lock) = (|class| words.class_name(class), |lock| words.lock(lock));
    status_box::draw(look, status, (&name, &lock), size, pixels);
    panel::draw_tip(look, tip, size, pixels);
}

/// The tech page's button held moves another line when its time comes, until the mouse lets go
/// (`EESEBSelect::ButtonUp` 005635d6) or another page shows.
fn repeat_tech(
    editing: &mut Editing,
    brush: &mut Brush,
    (words, events): (&Words, &[Event]),
    elapsed: std::time::Duration,
) {
    let now = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
    assert!(now >= brush.now, "a clock runs on");
    brush.now = now;
    let released = events.iter().any(|e| matches!(e, Event::MouseUp { .. }));
    if released || brush.tab != Tab::Players {
        brush.tech_held = None;
    }
    let moving = brush.tech_held.as_mut().and_then(|h| h.update(now).then_some(h.press));
    if let Some(press) = moving {
        editing.press_tech_page(brush.player, press, (&mut brush.tech, &words.tech_page));
    }
    assert!(!released || brush.tech_held.is_none(), "let go");
}

/// The ground's tints after an edit; a map of another size takes the camera to its centre.
fn map_changed(
    editing: &mut Editing,
    side: &mut f32,
    camera: &mut view::scene::Camera,
    shading: &scene::Shading,
) -> Option<Vec<[u8; 3]>> {
    let map = editing.world.map().ok()?;
    #[allow(clippy::cast_precision_loss, reason = "a small map")]
    let now = map.side() as f32;
    if (now - *side).abs() > 0.5 {
        *side = now;
        let middle = (now / 2.0, now / 2.0);
        camera.look_at(middle, map.height_at(middle.0, middle.1).unwrap_or(0.0));
    }
    assert!(now > 0.0, "a map has tiles");
    assert!((now - *side).abs() <= 0.5, "the side kept");
    Some(scene::tints(&map, shading))
}

/// The models of everything waiting to be placed under the mouse, which stand after the
/// scenario's units for a frame, and of them a gate's alone, which are outlined too.
fn all_ghosts(
    editing: &mut Editing,
    brush: &mut Brush,
    camera: &view::scene::Camera,
    mouse: ((i32, i32), (u32, u32)),
) -> (Vec<scene::Placed>, Vec<scene::Placed>) {
    find_ghost(editing, brush, camera, mouse);
    let mut models: Vec<scene::Placed> =
        brush.ghost.and_then(|(_, ghost)| ghost).and_then(|g| g.model).into_iter().collect();
    models.extend(wall_ghosts(editing, brush, camera, mouse));
    let gates = find_gate_ghosts(editing, brush, camera, mouse);
    models.extend(gates.iter().cloned());
    assert!(models.len() >= gates.len(), "the gate's among them");
    (models, gates)
}

/// The editor's leaving: Exit's question while it is asked, whether a Yes waits for the save
/// screen to close (the form's `+0x2b7`), and where the editor goes once it ends.
#[derive(Default)]
struct Leaving {
    question: Option<toolbar::Asking>,
    after_save: bool,
    to: Option<toolbar::Leave>,
}

impl Leaving {
    /// Asks Exit's question when it was pressed; when it cannot be drawn the editor just leaves.
    fn open(&mut self, root: &Path, asked: bool) {
        if asked && self.question.is_none() {
            self.question = toolbar::Asking::open(root);
            if self.question.is_none() {
                self.to = Some(toolbar::Leave::Menus);
            }
        }
        assert!(!asked || self.question.is_some() || self.to.is_some(), "asked or leaving");
    }

    /// The question's share of a frame: it takes the events while it is asked, a Yes asking for
    /// the save screen through `asked`.
    fn frame<'a>(&mut self, input: Input<'a>, asked: &mut Asked) -> Input<'a> {
        let Some(question) = &self.question else { return input };
        let answer = question.input(input.events);
        match answer {
            Some(toolbar::Answer::Save) => (*asked, self.after_save) = (Asked::Save, true),
            Some(toolbar::Answer::Leave) => self.to = Some(toolbar::Leave::Menus),
            Some(toolbar::Answer::Stay) | None => {}
        }
        if answer.is_some() {
            self.question = None;
        }
        assert!(self.question.is_some() || answer.is_some(), "asked until answered");
        Input { events: &[], held: &[], ..input }
    }

    /// After the save screen's share of a frame: whether the editor ends now, because it was told
    /// to, the save it waited for closed (saved or not, as the form opens again either way), or
    /// the load screen chose another scenario.
    fn after(&mut self, saving: &mut Saving) -> bool {
        if let Some(chosen) = saving.take_chosen() {
            self.to = Some(toolbar::Leave::Edit(chosen));
        } else if self.after_save && !saving.is_open() {
            self.to = Some(toolbar::Leave::Menus);
        }
        assert!(self.to.is_none() || !saving.is_open(), "no screen left open");
        self.to.is_some()
    }

    fn draw(&self, size: (u32, u32), pixels: &mut [u32]) {
        if let Some(question) = &self.question {
            question.draw(size, pixels);
        }
    }

    /// Goes where the editor left to, each a new run of this program as the menus start a game:
    /// the menus, or the editor on the scenario chosen. Closing the window goes nowhere.
    fn go(&self) {
        match &self.to {
            Some(toolbar::Leave::Menus) => {
                crate::go_back(&crate::game_flow::Menu::Main, (None, None))
            }
            Some(toolbar::Leave::Edit(path)) => {
                crate::start_game(("--edit", path.as_os_str()), false, 1);
            }
            None => {}
        }
        assert!(self.question.is_none() || self.to.is_none(), "answered before leaving");
    }
}

impl Words {
    /// The captions from the user's language DLL, and each terrain's name from `dbterrain`
    /// (its string, else its own name), `count` of them.
    fn load(root: &Path, count: usize) -> Words {
        let strings = crate::hud::language_dll(root);
        let string = |id: u32| {
            let mut text = vec![0u16; 256];
            let dll = strings.as_deref()?;
            let length = db::strings::string(dll, id, &mut text).ok()?;
            Some(String::from_utf16_lossy(&text[..length]))
        };
        let captions =
            panel::TABS.map(|(_, id, plain)| string(id).unwrap_or_else(|| plain.to_owned()));
        let raise_lower = [(0x4e32, "Raise/Lower"), (0x4e33, "Terrain")]
            .map(|(id, plain)| string(id).filter(|t| !t.is_empty()).unwrap_or(plain.to_owned()));
        let terrain_captions = [
            (0x501c, "Terrain"),
            (0x501e, "Bulldozer"),
            (0x501f, "Terrain Type"),
            (0x503e, "Terrain Color"),
        ]
        .map(|(id, plain)| string(id).filter(|t| !t.is_empty()).unwrap_or(plain.to_owned()));
        let object_words = [(0x32c9, "None"), (0x5033, "Units")]
            .map(|(id, plain)| string(id).filter(|t| !t.is_empty()).unwrap_or(plain.to_owned()));
        let pages =
            triggers::POOLS.map(|(_, id, plain)| string(id).unwrap_or_else(|| plain.to_owned()));
        let (terrains, listed) = terrain_names(root, count, &string);
        assert!(!terrains.is_empty(), "a terrain at least");
        assert!(captions.iter().all(|c| !c.is_empty()), "every tab captioned");
        assert!(!listed.is_empty(), "a terrain to paint");
        let class_names = class_names(root, &string);
        let objects = std::fs::read(root.join("game/data/db/dbobjects.dat")).unwrap_or_default();
        let named = |class: u32| {
            let name = class_names.get(class as usize).filter(|n| !n.is_empty()).cloned();
            name.unwrap_or_else(|| format!("class {class}"))
        };
        let mut units = placing::unit_list(&objects, &named);
        let mut techs = vec![game::techs::Tech::default(); game::techs::TECH_COUNT_MAX];
        let tree = std::fs::read(root.join("game/data/db/dbtechtree.dat")).unwrap_or_default();
        let used = game::techs::load(&tree, &mut techs).map_or(0, |c| c as usize);
        techs.truncate(used);
        placing::apply_techs(&mut units, &techs.iter().map(|t| t.id).collect());
        let colours = colour_list(root);
        let named_terrain = |t: &u8| (*t, terrains[usize::from(*t)].clone());
        let listed_names = listed.iter().map(named_terrain).collect();
        let folder = root.join(crate::saves::SCENARIOS_FOLDER).join(height_file::FOLDER);
        let files = story_page::files(&folder, height_file::HEIGHTS_EXTENSION);
        let map =
            map_page::Words::new(&string, listed_names, (crate::skirmish::map_types(root), files));
        let wall_techs = placing::wall_techs(&tree);
        let mut tech_lines = tech_lines(&tree, &class_names, &string);
        let tech_page =
            techs_page::Techs::of(&tech_lines.effect, &techs, &|o| tech_group(&objects, o));
        let table = |name: &str| std::fs::read(root.join("game/data/db").join(name));
        tech_lines.calamities =
            combos::calamity_lines(&table("dbcalamity.dat").unwrap_or_default(), &string);
        tech_lines.orders = combos::order_lines(&tech_lines.calamities);
        tech_lines.favorites = combos::favorite_lines(&objects, &named);
        tech_lines.graphics =
            combos::graphic_lines(&table("dbgfxeffects.dat").unwrap_or_default(), &string);
        let behavior = table("dbcpbehavior.dat").unwrap_or_default();
        tech_lines.variables = combos::variable_lines(&behavior, &string);
        tech_lines.ranges = combos::attribute_ranges(&behavior, &tech_lines.variables, &string);
        tech_lines.classes = combos::any_class_lines(&objects, &named, string(0x32c8));
        let sets = table("dbunitset.dat").unwrap_or_default();
        tech_lines.filters = combos::filter_lines(&string, &combos::filter_sets(&sets));
        tech_lines.goals = combos::goal_lines();
        tech_lines.tested = combos::attribute_lines(&string);
        let sorted = terrain_list::sorted(&listed, &terrains);
        let civilizations = civilizations::load(root, crate::campaign_progress::PLAYER);
        Words {
            story: story_page::Words::load(&string),
            diplomacy: diplomacy_page::Words::of(root, &string),
            player_lists: player_pages::Lists::new(&string, &civilizations),
            civilizations,
            locks: [crate::panel::LOCKED, crate::panel::UNLOCKED]
                .map(|id| string(id).unwrap_or_default()),
            player_colors: crate::skirmish::colour_table(root).unwrap_or_default(),
            techs: tech_lines,
            tech_page,
            sorted,
            raise_lower,
            terrain_captions,
            object_words,
            pages,
            terrains,
            colours,
            class_names,
            units,
            map,
            unit_captions: units_page::captions(&string),
            tips: toolbar::tips(&string, &captions),
            captions,
            hide_ui: string(0x215a).unwrap_or_else(|| "Hide UI".to_owned()),
            wall_techs,
        }
    }

    /// The words an object's default name uses (`object_name`).
    fn object_words(&self) -> object_name::Words<'_> {
        object_name::Words { none: &self.object_words[0], owners: &self.object_words[1] }
    }

    /// The words of a gate's lock, by its string.
    fn lock(&self, lock: u32) -> String {
        assert!(lock == crate::panel::LOCKED || lock == crate::panel::UNLOCKED, "a lock's");
        self.locks[usize::from(lock == crate::panel::UNLOCKED)].clone()
    }

    /// Class `class`'s name, or its number when it has none.
    fn class_name(&self, class: u32) -> String {
        let name = self.class_names.get(class as usize).filter(|n| !n.is_empty()).cloned();
        let name = name.unwrap_or_else(|| format!("class {class}"));
        assert!(!name.is_empty(), "a name to show");
        assert!(self.class_names.len() < 1 << 16, "classes are few");
        name
    }
}

/// Each terrain's name from `dbterrain` (its string, else its own name), `count` of them, and
/// those the editor lists.
fn terrain_names(
    root: &Path,
    count: usize,
    string: &dyn Fn(u32) -> Option<String>,
) -> (Vec<String>, Vec<u8>) {
    let (mut terrains, mut listed) = (Vec::new(), Vec::new());
    let table = std::fs::read(root.join("game/data/db/dbterrain.dat")).unwrap_or_default();
    let _ = db::variable::frame("dbterrain.dat", &table, &mut |piece| {
        if piece.kind != "terrain" {
            return;
        }
        let row = db::generated::dbterrain_terrain::Row::new(piece.record);
        let own = row.map(|r| String::from_utf8_lossy(r.name()).trim_end_matches('\0').to_owned());
        let named = row.filter(|r| r.name_string_id() > 0).and_then(|r| string(r.name_string_id()));
        if row.is_some_and(|r| r.show_in_editor() && r.slot() >= 0) {
            listed.extend(u8::try_from(terrains.len()));
        }
        terrains.push(named.filter(|n| !n.is_empty()).or(own).unwrap_or_default());
    });
    terrains.resize(count.max(1), String::new());
    listed.retain(|t| usize::from(*t) < terrains.len());
    if listed.is_empty() {
        listed = (0..terrains.len().min(256)).map(|t| u8::try_from(t).expect("bounded")).collect();
    }
    for (at, name) in terrains.iter_mut().enumerate() {
        if name.is_empty() {
            *name = format!("terrain {at}");
        }
    }
    assert!(terrains.len() >= count, "a name a terrain");
    assert!(terrains.iter().all(|t| !t.is_empty()), "every terrain named");
    (terrains, listed)
}

/// The trigger forms' tech lists (`combos::tech_lists`) from `dbtechtree.dat`'s epochs and techs.
fn tech_lines(
    table: &[u8],
    class_names: &[String],
    string: &dyn Fn(u32) -> Option<String>,
) -> combos::TechLists {
    let mut pieces = Vec::new();
    let _ = db::variable::frame("dbtechtree.dat", table, &mut |piece| {
        if piece.kind == "tech" {
            let row = db::generated::dbtechtree_tech::Row::new(piece.record);
            pieces.extend(row.map(|r| combos::TechPiece {
                id: r.tech_id(),
                epoch: piece.kind == "epoch",
                object: r.object(),
                name_string_id: r.name_string_id(),
                listed: r.listed(),
                creates_object: r.creates_object(),
            }));
        } else if piece.kind == "epoch" {
            let row = db::generated::dbtechtree_epoch::Row::new(piece.record);
            pieces.extend(row.map(|r| combos::TechPiece {
                id: r.tech_id(),
                epoch: piece.kind == "epoch",
                object: r.object(),
                name_string_id: r.name_string_id(),
                listed: r.listed(),
                creates_object: r.creates_object(),
            }));
        }
    });
    let class = |class: u32| class_names.get(class as usize).filter(|n| !n.is_empty()).cloned();
    combos::tech_lists(&pieces, &class, string)
}

/// The tech tree page's radio for the class a tech makes (00566600): a building, a hero (unit
/// kind 0x1b) or any other unit, or a technology when it makes none.
fn tech_group(objects: &[u8], object: i32) -> techs_page::Group {
    use db::generated::dbobjects::{RECORD_BYTES, Row};
    let table = db::Table::parse(objects, RECORD_BYTES).ok();
    let class = u32::try_from(object).ok();
    let row = table.zip(class).and_then(|(table, class)| table.record(class)).and_then(Row::new);
    let Some(row) = row else { return techs_page::Group::Technologies };
    assert!(object >= 0, "a class");
    assert!(!objects.is_empty(), "a table with it");
    if building_class(row.unit_class()) {
        techs_page::Group::Buildings
    } else if row.unit_kind() == 0x1b {
        techs_page::Group::Heroes
    } else {
        techs_page::Group::Units
    }
}

/// Each `dbobjects` class's name from the language DLL (`name_string_id`), empty for none.
fn class_names(root: &Path, string: &dyn Fn(u32) -> Option<String>) -> Vec<String> {
    use db::generated::dbobjects::{RECORD_BYTES, Row};
    let bytes = std::fs::read(root.join("game/data/db/dbobjects.dat")).unwrap_or_default();
    let Ok(table) = db::Table::parse(&bytes, RECORD_BYTES) else { return Vec::new() };
    let names: Vec<String> = (0..table.count())
        .map(|position| {
            let row = table.record(position).and_then(Row::new);
            let id = row.and_then(|r| u32::try_from(r.name_string_id()).ok());
            id.filter(|id| *id > 0).and_then(string).unwrap_or_default()
        })
        .collect();
    assert_eq!(names.len(), table.count() as usize, "a name per class");
    assert!(names.len() < 1 << 16, "classes are few");
    names
}

/// The terrain colour list (`EEUIFSETerrain` 0059b710 fills `EESEUITerrainColorLB` with every
/// terrain type whose `show_in_editor` is set, in the table's order): each type's position
/// and name.
fn colour_list(root: &Path) -> Vec<(u32, String)> {
    use db::generated::dbterraintype::{RECORD_BYTES, Row};
    let bytes = std::fs::read(root.join("game/data/db/dbterraintype.dat")).unwrap_or_default();
    let Ok(table) = db::Table::parse(&bytes, RECORD_BYTES) else { return Vec::new() };
    let listed: Vec<(u32, String)> = (0..table.count())
        .filter_map(|at| {
            let row = table.record(at).and_then(Row::new).filter(Row::show_in_editor)?;
            let name = String::from_utf8_lossy(row.name());
            Some((at, name.trim_end_matches('\0').to_owned()))
        })
        .collect();
    assert!(listed.len() <= table.count() as usize, "a type at most once");
    assert!(listed.windows(2).all(|w| w[0].0 < w[1].0), "in the table's order");
    listed
}

/// The ghost outline's colours: every tile takes the class, or one does not.
const GHOST_CLEAR: u32 = 0x0000_ff00;
const GHOST_BLOCKED: u32 = 0x00ff_0000;

/// The ground highlight the editor shows this frame (`view::highlight`): the area a trigger is
/// picking, its tiles; else, in the elevation and terrain tabs (the tabs the table at
/// `008adfde` flags) with the mouse over the map, the brush's square around the tile under it
/// (`EEUIFSEElevation::UpdateMouse` 005910cf, centred on the tile;
/// `EEUIFSETerrain::UpdateMouse` 0059c905, the terrain brush's square around the grid points
/// it paints, from the point under the mouse, for which the port takes the tile's centre).
fn highlight(
    editing: &mut Editing,
    brush: &Brush,
    camera: &view::scene::Camera,
    (mouse, size): ((i32, i32), (u32, u32)),
) -> Option<view::highlight::Highlight> {
    use view::highlight::{ALPHA, COLOUR, of_rectangle};
    #[allow(clippy::cast_precision_loss, reason = "tiles of a small map")]
    let float = |value: u32| value as f32;
    if brush.tab == Tab::Triggers {
        // The area page shows its area, and the one being drawn (`EESETSArea::HandleMouse`
        // 0056dccf and `UpdateControlsFromData` 0056da64, the editor's `+0x244`).
        let drawn = brush.pick_area.filter(|pick| !pick.point).and_then(|pick| pick.tiles());
        let drawn = drawn.map(|(x0, y0, x1, y1)| (float(x0), float(y0), float(x1), float(y1)));
        let (x0, y0, x1, y1) = drawn.or_else(|| editing.area_place(&brush.trigger))?;
        return Some(of_rectangle([y1, x0, x1, y0], COLOUR, ALPHA));
    }
    let centred = match brush.tab {
        Tab::Elevation => true,
        Tab::Terrain => false,
        _ => return None,
    };
    let over_map = !brush.shown_tab().holds(panel::to_design(mouse, size));
    let (x, y) = editing.tile_under(camera, mouse, false).filter(|_| over_map)?;
    let point = if centred { (float(x), float(y)) } else { (float(x) + 0.5, float(y) + 0.5) };
    let found = of_rectangle(view::highlight::brush(point, brush.radius(), centred), COLOUR, ALPHA);
    assert!(found.columns.0 <= found.columns.1 && found.rows.0 <= found.rows.1, "a square");
    assert_eq!(found.argb, 0x80ff_ffff, "white at one half");
    Some(found)
}

/// While a unit class is armed in the units tab, its placement ghost under the mouse
/// (`placing::Ghost`), found again only when the owner, class, tile or scenario changes;
/// `brush.ghost` holds it, and none when nothing is armed or the mouse is off the map.
fn find_ghost(
    editing: &mut Editing,
    brush: &mut Brush,
    camera: &view::scene::Camera,
    (mouse, size): ((i32, i32), (u32, u32)),
) {
    let armed = brush
        .placing
        .filter(|_| brush.tab == Tab::Units && brush.builder == placing::Builder::Unit);
    let over_map = !brush.shown_tab().holds(panel::to_design(mouse, size));
    let held = brush.moving.flatten().filter(|_| over_map);
    if let Some(id) = held {
        // The unit held shows its ghost as one waiting to be placed does (`Execute` 00597472).
        let Some(tile) = editing.tile_under(camera, mouse, true) else { return };
        let key = (u8::MAX, u16::try_from(id & 0xffff).unwrap_or(0), tile, editing.undo.len());
        if brush.ghost.as_ref().is_none_or(|(kept, _)| *kept != key) {
            let under = editing.unit_under(camera, mouse);
            brush.ghost = Some((key, editing.moving_ghost(id, (tile, under))));
        }
        return;
    }
    let tile = armed.filter(|_| over_map).and_then(|_| editing.tile_under(camera, mouse, true));
    let (Some(class), Some(tile)) = (armed, tile) else {
        brush.ghost = None;
        return;
    };
    let key = (brush.owner, class, tile, editing.undo.len());
    if brush.ghost.as_ref().is_none_or(|(kept, _)| *kept != key) {
        // The unit under the mouse as the tile was entered, a carrier the ghost may board.
        let under = editing.unit_under(camera, mouse);
        brush.ghost = Some((key, editing.ghost((brush.owner, class), (tile, under))));
    }
    assert!(brush.ghost.is_some(), "a ghost looked for");
}

/// While a wall class is armed and its first click made, the ghosts along the line to the tile
/// under the mouse (`Editing::wall_ghosts`); none otherwise. A gate's three ghosts are
/// `find_gate_ghosts`'s.
fn wall_ghosts(
    editing: &mut Editing,
    brush: &Brush,
    camera: &view::scene::Camera,
    (mouse, size): ((i32, i32), (u32, u32)),
) -> Vec<scene::Placed> {
    let armed = brush
        .placing
        .filter(|_| brush.tab == Tab::Units && brush.builder == placing::Builder::Wall);
    let over_map = !brush.shown_tab().holds(panel::to_design(mouse, size));
    let (Some(class), Some(start)) = (armed.filter(|_| over_map), brush.wall_start) else {
        return Vec::new();
    };
    let Some(end) = editing.tile_under(camera, mouse, true) else { return Vec::new() };
    editing.wall_ghosts((brush.owner, class), (start, end))
}

/// While a gate class is armed in the units tab, its three ghosts under the mouse
/// (`Editing::gate_ghosts`), found again only when the owner, class, tile or scenario changes;
/// `brush.gate_ghosts` holds them, and none when nothing is armed, the mouse is off the map or
/// no marked wall piece stands there.
fn find_gate_ghosts(
    editing: &mut Editing,
    brush: &mut Brush,
    camera: &view::scene::Camera,
    (mouse, size): ((i32, i32), (u32, u32)),
) -> Vec<scene::Placed> {
    let armed = brush
        .placing
        .filter(|_| brush.tab == Tab::Units && brush.builder == placing::Builder::Gate);
    let over_map = !brush.shown_tab().holds(panel::to_design(mouse, size));
    let tile = armed.filter(|_| over_map).and_then(|_| editing.tile_under(camera, mouse, true));
    let (Some(class), Some(tile)) = (armed, tile) else {
        brush.gate_ghosts = None;
        return Vec::new();
    };
    let key = (brush.owner, class, tile, editing.undo.len());
    if brush.gate_ghosts.as_ref().is_none_or(|(kept, _)| *kept != key) {
        brush.gate_ghosts = Some((key, editing.gate_ghosts((brush.owner, class), tile)));
    }
    assert!(brush.gate_ghosts.is_some(), "the gate's ghosts looked for");
    assert!(brush.tab == Tab::Units, "a gate is armed on the units tab");
    brush.gate_ghosts.as_ref().map(|(_, ghosts)| ghosts.clone()).unwrap_or_default()
}

/// Two opposite corners of a brush's outline, in tiles.
type Corners = ((i32, i32), (i32, i32));

/// The brush's ghost, the outline of what it would place and the gate's ghosts, over the scene.
fn draw_ghosts(
    (brush, preview, gates): (&Brush, Option<Corners>, &[scene::Placed]),
    (map, camera): (&rts_engine::map::Map<'_>, &view::scene::Camera),
    (size, pixels): ((u32, u32), &mut [u32]),
) {
    assert_eq!(pixels.len(), (size.0 * size.1) as usize, "a whole frame");
    draw_ghost(brush, (map, camera), (size, pixels));
    if let Some(outline) = preview {
        placing::draw_outline(map, camera, outline, (GHOST_CLEAR, size, pixels));
    }
    draw_gate_ghosts(gates, (map, camera), (size, pixels));
}

/// Each gate ghost stands on one tile, outlined in the colour of an allowed tile: it is shown
/// only where the gate fits (`FUN_005f5224` sets its flag, `FUN_0050a4a1` draws the tile's edges
/// in `00912cb8` = (0, 1, 0), a refused tile's in `00912ca8` = (1, 0, 0)).
fn draw_gate_ghosts(
    ghosts: &[scene::Placed],
    (map, camera): (&rts_engine::map::Map<'_>, &view::scene::Camera),
    (size, pixels): ((u32, u32), &mut [u32]),
) {
    assert_eq!(pixels.len(), (size.0 * size.1) as usize, "a whole frame");
    assert!(ghosts.iter().all(|g| g.x >= 0.0 && g.y >= 0.0), "on the map");
    for ghost in ghosts {
        #[allow(clippy::cast_possible_truncation, reason = "a tile of a small map")]
        let corner = (ghost.x.floor() as i32, ghost.y.floor() as i32);
        let to = (corner.0 + 1, corner.1 + 1);
        placing::draw_outline(map, camera, (corner, to), (GHOST_CLEAR, size, pixels));
    }
}

/// In the terrain and elevation tabs, with the mouse over the map, the square the brush would
/// paint there (`tools::brush_outline`).
fn find_brush_preview(
    editing: &mut Editing,
    brush: &Brush,
    camera: &view::scene::Camera,
    (mouse, size): ((i32, i32), (u32, u32)),
) -> Option<((i32, i32), (i32, i32))> {
    let over_map = !brush.shown_tab().holds(panel::to_design(mouse, size));
    let brushing = matches!(brush.tab, Tab::Terrain | Tab::Elevation) && !brush.tab.covers();
    if !(over_map && brushing) || brush.dragging_level {
        return None;
    }
    let tile = editing.tile_under(camera, mouse, false)?;
    Some(tools::brush_outline(tile, brush.radius()))
}

/// The ghost `find_ghost` kept, as its footprint's outline.
fn draw_ghost(
    brush: &Brush,
    (map, camera): (&rts_engine::map::Map<'_>, &view::scene::Camera),
    (size, pixels): ((u32, u32), &mut [u32]),
) {
    assert_eq!(pixels.len(), (size.0 * size.1) as usize, "a whole frame");
    if let Some((_, Some(ghost))) = brush.ghost {
        let to = (ghost.corner.0 + ghost.side, ghost.corner.1 + ghost.side);
        assert!(ghost.side >= 1, "a footprint of a tile at least");
        let colour = if ghost.clear { GHOST_CLEAR } else { GHOST_BLOCKED };
        placing::draw_outline(map, camera, (ghost.corner, to), (colour, size, pixels));
    }
}

impl Brush {
    fn new(editing: &Editing, words: &Words) -> Brush {
        let first = editing.player_rows().first().map_or(1, |r| r.index);
        // The terrain list opens on its first line, the first by name (0059b710).
        let terrain = words.sorted[0];
        let mut brush = Brush {
            tab: Tab::Map,
            terrain,
            colour: None,
            level: 0,
            cliff_level: 0,
            mode: Mode::Land,
            size: 0,
            moving: None,
            clicked: None,
            removing: false,
            adding: None,
            selection: selection::Selection::default(),
            cargo_chosen: 0,
            shift: false,
            grid: 0,
            lasso: None,
            dragging: false,
            right: right_button::Held::default(),
            sampling: false,
            pick_area: None,
            camera_to: None,
            ghost: None,
            gate_ghosts: None,
            tops: terrain_list::Tops::default(),
            bulldozer: false,
            facing: 1,
            player: first,
            player_page: player_pages::Page::default(),
            tech: techs_page::Choice::default(),
            map: map_page::Choice::default(),
            open: None,
            typed: None,
            template: player_pages::template(),
            trigger: trigger_form::Choice::default(),
            story: story_page::Choice::default(),
            stroke: None,
            dragging_level: false,
            last_player: 1,
            over_column: false,
            owner: 1,
            filter: 0,
            sort: 0,
            unit_line: 0,
            placing: None,
            builder: placing::Builder::Unit,
            wall_start: None,
            asked: Asked::Nothing,
            exit_asked: false,
            builder_asked: false,
            hidden: false,
            tech_held: None,
            now: 0,
            tabbed: see_through::Tabbed::default(),
            modifiers: (false, false),
            stat_pressed: None,
        };
        assert!(brush.player > 0, "a player, not the world");
        assert!(tools::BRUSH_RADII[brush.size] == 2, "Tiny, as the original checks it");
        editing.show_lines(&mut brush, words);
        brush
    }

    fn radius(&self) -> u32 {
        let radius = tools::BRUSH_RADII[self.size.min(tools::BRUSH_RADII.len() - 1)];
        assert!((2..=6).contains(&radius), "one of the five brushes");
        assert!(self.size < tools::BRUSH_RADII.len(), "a brush that exists");
        radius
    }

    /// The level the elevation brush paints at: Paint Cliffs keeps its own.
    fn shown_level(&self) -> i32 {
        let level = if self.mode == Mode::Water { self.cliff_level } else { self.level };
        assert!((LEVEL_MIN..=LEVEL_MAX).contains(&level), "a level the brush takes");
        assert!(self.mode != Mode::Water || level <= panel::CLIFF_LEVELS.1, "a cliff's");
        level
    }

    /// Sets the level of the mode chosen, held to its slider.
    fn take_level(&mut self, level: i32) {
        let cliffs = self.mode == Mode::Water;
        let (low, high) = if cliffs { panel::CLIFF_LEVELS } else { (LEVEL_MIN, LEVEL_MAX) };
        let kept = level.clamp(low, high);
        *(if cliffs { &mut self.cliff_level } else { &mut self.level }) = kept;
        assert_eq!(self.shown_level(), kept, "the mode's own");
        assert!(kept == level || level < low || level > high, "only held to the range");
    }

    /// The tab as it lies over the map: with Hide UI the trigger screen leaves the map the view
    /// down to the panel (`SetGameView` 0058f883 with the full rectangle).
    fn shown_tab(&self) -> Tab {
        let shown = if self.hidden && self.tab == Tab::Triggers { Tab::Map } else { self.tab };
        assert!(shown == self.tab || self.hidden, "hidden, or as it is");
        assert!(!shown.covers() || shown == self.tab, "never a full tab instead");
        shown
    }

    /// Whether the digits choose a player: the player's combo box shows (`UpdateKeyboard`
    /// 0058f997 asks whether it is enabled), in the units tab with the Players radio on.
    fn open_to_digits(&self) -> bool {
        let open = self.tab == Tab::Units && self.owner > 0;
        assert!(!open || self.owner <= 16, "a player's slot");
        open
    }

    /// The tech page shows the player the Units tab places for, whose combo box it shares.
    fn show_tech_player(&mut self, editing: &Editing) {
        let wanted = if self.owner > 0 { self.owner } else { self.last_player };
        if editing.player_rows().iter().any(|r| r.index == u32::from(wanted)) {
            self.player = u32::from(wanted);
        }
        assert!(self.player > 0, "a player, not the world");
        assert!(self.owner <= 16, "a player's slot");
    }

    /// What the next click on the map does in the units tab.
    fn armed(&self) -> &'static str {
        let armed = match (self.moving, self.removing, self.adding) {
            (Some(None), _, _) => "Click the unit to move.",
            (Some(Some(_)), _, _) => "Click where it goes.",
            (_, true, _) => "Click the unit to delete.",
            (_, _, Some(None)) => "Click the unit to copy.",
            (_, _, Some(Some(_))) => "Click where the copy goes.",
            _ if self.placing.is_some() => "Click where it goes; Escape stops.",
            _ => "",
        };
        assert!(armed.len() < 64, "a short hint");
        assert!(armed.is_empty() || armed.starts_with("Click"), "a hint to click");
        armed
    }
}

/// One input event: keys choose and arm, the left button on the panel presses its controls and
/// on the map edits as the tab says, the right button does what the tab says
/// (`right_button`). Whether the map changed.
fn handle(
    event: &Event,
    editing: &mut Editing,
    brush: &mut Brush,
    (camera, words, path): (&view::scene::Camera, &Words, &str),
) -> bool {
    // A press while text is typed into the trigger screen writes it first, whatever the press
    // changes (`EESETriggerScreen::CommitCurrentPanel` 0056cc40, which `SelectEntry`,
    // `ShowTab` and `SelectName` run before they change the list, page or selection).
    if brush.trigger.typing.is_some() && matches!(event, Event::MouseDown { .. }) {
        editing.type_trigger_text(&mut brush.trigger);
        assert!(brush.trigger.typing.is_none(), "the typed text is written");
    }
    if brush.tab == Tab::Story && story_page::handle(event, editing, &mut brush.story) {
        return false;
    }
    if brush.trigger.typing.is_some() {
        return type_text(event, editing, brush);
    }
    if type_seed(event, brush)
        || type_number(event, brush)
        || player_pages::type_row(event, editing, brush)
    {
        return false;
    }
    handle_untyping(event, editing, brush, (camera, words, path))
}

/// [`handle`] for an event while no text is being typed.
fn handle_untyping(
    event: &Event,
    editing: &mut Editing,
    brush: &mut Brush,
    (camera, words, path): (&view::scene::Camera, &Words, &str),
) -> bool {
    if status_box::handle(event, editing, brush) {
        return false;
    }
    if let Some(changed) = right_button::handle(event, editing, brush, camera) {
        return changed;
    }
    let size = crate::display::frame();
    if let Event::MouseMoved { x, y } = *event {
        brush.over_column = panel::to_design((x, y), size).0 < units_page::COLUMN.0;
    }
    let on_panel = |x: i32, y: i32| brush.shown_tab().holds(panel::to_design((x, y), size));
    match *event {
        Event::KeyDown(KEY_ESCAPE) => cancel(brush),
        Event::KeyDown(platform::KEY_CONTROL) | Event::KeyUp(platform::KEY_CONTROL) => {
            brush.modifiers.0 = matches!(event, Event::KeyDown(_));
        }
        Event::KeyDown(platform::KEY_ALT) | Event::KeyUp(platform::KEY_ALT) => {
            brush.modifiers.1 = matches!(event, Event::KeyDown(_));
        }
        Event::KeyDown(platform::KEY_TAB) => brush.tabbed.step(),
        Event::KeyDown(key) if hotkey(key, brush, editing).is_some() => {
            let action = hotkey(key, brush, editing).expect("just found");
            return act(action, editing, brush, (words, path));
        }
        Event::Wheel { delta_y_thousandths, .. } if delta_y_thousandths != 0 && scrolls(brush) => {
            let action = scroll_action(brush, if delta_y_thousandths > 0 { -1 } else { 1 });
            return act(action, editing, brush, (words, path));
        }
        Event::Wheel { delta_y_thousandths, .. }
            if brush.tab == Tab::Triggers && delta_y_thousandths != 0 =>
        {
            // The wheel scrolls the list box in view: content moving down shows earlier lines.
            let lines = if delta_y_thousandths > 0 { -1 } else { 1 };
            trigger_press(trigger_form::Press::ListScroll(lines), editing, brush, words);
        }
        Event::KeyDown(KEY_SHIFT) | Event::KeyUp(KEY_SHIFT) => {
            brush.shift = matches!(event, Event::KeyDown(_));
        }
        Event::KeyDown(platform::KEY_SPACE) | Event::KeyUp(platform::KEY_SPACE) => {
            brush.sampling = matches!(event, Event::KeyDown(_));
        }
        Event::KeyDown(KEY_DELETE) if brush.tab == Tab::Units => {
            return editing.delete_selection(brush, brush.shift);
        }
        Event::KeyUp(key) if brush.tab == Tab::Units && turn_key(key).is_some() => {
            editing.rotate_selection(brush, turn_key(key).expect("a key of the rotation's"));
        }
        // Enter in the unit list starts the placement (`EEUIFSELBUnitList::UpdateKeyboard`
        // 00589c4b).
        Event::KeyDown(KEY_RETURN) if brush.tab == Tab::Units => start_placement(brush, words),
        // A digit that chose a player in the player's box chooses no tab.
        Event::Text(key) if brush.open_to_digits() && key.is_ascii_digit() => {}
        Event::Text(key) => return choose(brush, key, words, (editing, path)),
        Event::MouseDown { button: Button::Left, x, y } if on_panel(x, y) => {
            let controls = editing.controls(brush, words);
            if let Some(action) = panel::hit(&controls, panel::to_design((x, y), size)) {
                brush.dragging_level = matches!(action, Action::LevelAt(_));
                return act(action, editing, brush, (words, path));
            }
        }
        Event::MouseDown { button: Button::Left, x, y } => {
            let tile = editing.tile_under(camera, (x, y), false);
            if matches!(brush.tab, Tab::Terrain | Tab::Elevation) {
                // A stroke may start off the map (`EEUIFSEPaint::MouseLButtonDown` 00593dfa).
                editing.checkpoint();
                brush.stroke = Some(tile);
                return tile.is_some_and(|tile| editing.dab(brush, tile));
            }
            if brush.tab == Tab::Triggers {
                press_on_trigger_map(editing, brush, (camera, (x, y)));
            } else if brush.tab == Tab::Units && brush.armed().is_empty() {
                (brush.lasso, brush.dragging) = (Some((x, y)), false);
            }
        }
        Event::MouseMoved { x, y } if brush.dragging_level => {
            let controls = editing.controls(brush, words);
            if let Some(level) = panel::drag_level(&controls, panel::to_design((x, y), size)) {
                brush.take_level(level);
            }
        }
        Event::MouseMoved { x, y } if brush.lasso.is_some() => {
            brush.dragging |= brush.lasso.is_some_and(|from| crate::presses::dragged(from, (x, y)));
        }
        Event::MouseMoved { x, y } if brush.stroke.is_some() => {
            let from = brush.stroke.flatten();
            brush.stroke = Some(editing.tile_under(camera, (x, y), false));
            let Some(to) = brush.stroke.flatten() else { return false };
            if from == Some(to) {
                return false;
            }
            let mut done = false;
            // Back on the map, a stroke goes on from where it came in **[simplified: the
            // original's line starts at the last point off it]**.
            let line = from.map_or_else(|| vec![to], |from| Editing::line(from, to));
            for tile in line {
                done |= editing.dab(brush, tile);
            }
            return done;
        }
        Event::MouseUp { button: Button::Left, x, y }
            if brush.stroke.is_some()
                || brush.dragging_level
                || (on_panel(x, y) && brush.lasso.is_none() && brush.pick_area.is_none()) =>
        {
            brush.stroke = None;
            brush.dragging_level = false;
        }
        // The middle button grabs the view (`crate::hand`); it does not edit.
        Event::MouseUp { button: Button::Left, x, y } if brush.tab == Tab::Triggers => {
            release_on_trigger_map(editing, brush, (camera, (x, y)), words);
        }
        Event::MouseUp { button: Button::Left, x, y }
            if units::release(editing, brush, camera, (x, y)) => {}
        Event::MouseUp { button, x, y } if button != Button::Middle => {
            brush.lasso = None;
            let changed = apply(editing, camera, brush, (button, (x, y)));
            return changed | core::mem::take(&mut editing.levelled);
        }
        _ => {}
    }
    false
}

/// What the key `key` does as one of the editor's own hotkeys (`toolbar::hotkey`), if it is one.
fn hotkey(key: platform::Key, brush: &Brush, editing: &Editing) -> Option<Action> {
    let code = platform::scan_code(key)?;
    let players = brush.open_to_digits().then(|| editing.playing());
    let found = toolbar::hotkey(code, brush.modifiers, players)?;
    assert!(players.is_some() || !matches!(found, toolbar::Hotkey::Player(_)), "with the box");
    Some(match found {
        toolbar::Hotkey::Press(action) => action,
        toolbar::Hotkey::Player(line) => Action::BoxLine(PanelBox::Owner, line),
    })
}

/// Whether the wheel scrolls something of the panel's: an open combo box's list, or the units
/// tab's list while the mouse was last on its column.
fn scrolls(brush: &Brush) -> bool {
    let scrolls = brush.open.is_some() || (brush.tab == Tab::Units && brush.over_column);
    assert!(!scrolls || brush.tab != Tab::Story, "nothing to scroll there");
    scrolls
}

/// What one notch of the wheel does then: content moving down shows earlier lines.
fn scroll_action(brush: &Brush, by: i32) -> Action {
    assert!(scrolls(brush), "something to scroll");
    assert!(by == 1 || by == -1, "a notch");
    if brush.open.is_some() { Action::BoxScroll(by) } else { Action::UnitLine(by) }
}

/// Typing into one of the map tab's number boxes, as into the seed's; whether the event was
/// the box's.
fn type_number(event: &Event, brush: &mut Brush) -> bool {
    let Some(at) = brush.map.typing_number else { return false };
    match *event {
        Event::Text(c) => brush.map.type_number(at, Some(c)),
        Event::KeyDown(KEY_BACKSPACE) | Event::KeyRepeat(KEY_BACKSPACE) => {
            brush.map.type_number(at, None);
        }
        Event::KeyDown(KEY_RETURN | KEY_ESCAPE) => brush.map.typing_number = None,
        Event::MouseDown { .. } => {
            brush.map.typing_number = None;
            return false;
        }
        Event::KeyDown(_) => {}
        _ => return false,
    }
    assert!(at < map_page::NUMBERS.len(), "one of four boxes");
    assert!(brush.map.numbers[at].len() <= map_page::NUMBER_DIGITS, "a short number");
    true
}

/// Typing into the map tab's seed box: digits, Backspace, and Return or Escape or a press
/// anywhere ending it; whether the event was the box's.
fn type_seed(event: &Event, brush: &mut Brush) -> bool {
    if !brush.map.typing {
        return false;
    }
    match *event {
        Event::Text(c) => brush.map.type_seed(Some(c)),
        Event::KeyDown(KEY_BACKSPACE) | Event::KeyRepeat(KEY_BACKSPACE) => {
            brush.map.type_seed(None);
        }
        Event::KeyDown(KEY_RETURN | KEY_ESCAPE) => brush.map.typing = false,
        Event::MouseDown { .. } => {
            brush.map.typing = false;
            return false;
        }
        Event::KeyDown(_) => {}
        _ => return false,
    }
    assert!(brush.map.seed.len() <= map_page::SEED_DIGITS, "a short number");
    true
}

/// A combo box of the panel opened, scrolled or given a line.
fn box_action(action: &Action, editing: &mut Editing, brush: &mut Brush, words: &Words) {
    let owner_line = usize::from(brush.owner.saturating_sub(1));
    let rows = editing.player_rows();
    // The lines of a box of the players tab, and the one chosen; row 0 is the one for all.
    let of_players = |which: PanelBox, template: &tools::PlayerRow| -> Option<(usize, usize)> {
        let lists = &words.player_lists;
        let (lines, at) = match which {
            PanelBox::MaxPlayers => lists.counts(editing.max_players()),
            PanelBox::StartEpoch(n) | PanelBox::EndEpoch(n) | PanelBox::Civilization(n) => {
                let all = core::iter::once(template).chain(&rows);
                lists.lines(which, all.into_iter().find(|r| r.index == u32::from(n))?)
            }
            PanelBox::TechPlayer => {
                let at = rows.iter().position(|r| r.index == brush.player).unwrap_or(0);
                return Some((rows.len(), at));
            }
            _ => return None,
        };
        Some((lines.len(), at))
    };
    match *action {
        Action::OpenBox(which) => {
            let at = match which {
                PanelBox::Owner => owner_line,
                _ => of_players(which, &brush.template)
                    .map_or_else(|| words.map.lines(which, &brush.map).1, |(_, at)| at),
            };
            brush.open = boxes::toggle(brush.open, which, at);
        }
        Action::BoxScroll(by) => {
            let count = match brush.open {
                Some((PanelBox::Owner, _)) => editing.playing() as usize,
                Some((which, _)) => of_players(which, &brush.template)
                    .map_or_else(|| words.map.lines(which, &brush.map).0.len(), |(count, _)| count),
                None => 0,
            };
            brush.open = boxes::scroll(brush.open, by, count);
        }
        Action::BoxLine(PanelBox::Owner, line) => {
            brush.open = None;
            brush.owner = units_page::players_owner(0, line as usize);
            refill(brush, words);
        }
        Action::BoxLine(
            which @ (PanelBox::StartEpoch(_)
            | PanelBox::EndEpoch(_)
            | PanelBox::Civilization(_)
            | PanelBox::MaxPlayers),
            line,
        ) => {
            brush.open = None;
            player_pages::choose((which, line), editing, brush, words);
        }
        // The box is the Units tab's own, so its player is the one placed for too.
        Action::BoxLine(PanelBox::TechPlayer, line) => {
            brush.open = None;
            if let Some(row) = rows.get(line as usize) {
                brush.player = row.index;
                brush.last_player = u8::try_from(row.index).expect("sixteen players");
                if brush.owner > 0 {
                    brush.owner = brush.last_player;
                }
            }
        }
        Action::BoxLine(which, line) => {
            brush.open = None;
            map_page::choose(which, line as usize, &mut brush.map, &words.map);
        }
        _ => {}
    }
    assert!(brush.owner <= 16, "an owner's slot");
    assert!(brush.open.is_none() || !matches!(action, Action::BoxLine(..)), "a line closes it");
}

/// The units tab's unit list: an owner, filter, sort or line chosen, or Place arming the line's
/// class.
fn step_list(action: &Action, brush: &mut Brush, words: &Words) {
    match *action {
        // A change of the list's owner, filter or sort refills it and, while a class is being
        // placed, starts the placement again from the new first line (`RestartPlacement`
        // 0058bd07: `StartPlacement` when the placing flag, `+0x13c`, is set).
        Action::UnitWorld(world) => {
            let player = usize::from(brush.last_player.saturating_sub(1));
            if brush.owner > 0 {
                brush.last_player = brush.owner;
            }
            brush.owner = if world { 0 } else { units_page::players_owner(brush.owner, player) };
            refill(brush, words);
        }
        Action::UnitFilter(filter) => {
            brush.filter = filter.min(placing::FILTERS - 1);
            refill(brush, words);
        }
        Action::UnitSort(sort) => {
            brush.sort = sort.min(placing::SORTS - 1);
            refill(brush, words);
        }
        // Choosing a line only chooses it: a class being placed stays armed until the line is
        // activated (`OnLineActivated` 00589993 is the one that starts a placement).
        Action::UnitPick(at) => {
            let count = placing::shown(&words.units, brush.owner, brush.filter, brush.sort).len();
            if brush.unit_line == at {
                start_placement(brush, words);
            } else if at < count {
                brush.unit_line = at;
            }
        }
        Action::UnitLine(d) => {
            // A list box stops at its ends.
            let count = placing::shown(&words.units, brush.owner, brush.filter, brush.sort).len();
            brush.unit_line =
                brush.unit_line.saturating_add_signed(d as isize).min(count.saturating_sub(1));
        }
        Action::Place => start_placement(brush, words),
        _ => {}
    }
    assert!(brush.filter < placing::FILTERS, "a filter of six");
    assert!(brush.sort < placing::SORTS, "a sort of three");
}

/// `TMGetTime()`, the seed `ScatterTerrainObjects_00598b7a` stores into its generator: the
/// milliseconds of the clock, wrapping.
fn time_seed() -> u32 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let milliseconds = since.map_or(1, |d| d.as_millis());
    #[allow(clippy::cast_possible_truncation, reason = "the low word, as a millisecond clock")]
    let seed = milliseconds as u32;
    assert!(milliseconds > 0, "a clock past the epoch");
    seed
}

/// The left button's dab at `tile` in the terrain or elevation tab; whether the map changed.
impl Editing {
    fn dab(&mut self, brush: &Brush, tile: (u32, u32)) -> bool {
        let radius = brush.radius();
        let done = match brush.tab {
            Tab::Terrain if brush.bulldozer => self.bulldoze(tile, radius),
            Tab::Terrain => {
                // The square, its objects, then the cliffs (`EESEAPaintTerrain::Execute`).
                let painting = (brush.terrain, brush.colour);
                let painted = self.paint_square_of(tile, radius, painting).ok().flatten();
                if painted.is_none() {
                    return false;
                }
                let (x, y, r) = (i64::from(tile.0), i64::from(tile.1), i64::from(radius));
                let mut random = rts_engine::random::Random::with_state(time_seed());
                let rectangle = ((x - r, x + r), (y + r, y - r));
                let scattered = self.scatter(brush.terrain, rectangle, &mut random).unwrap_or(0);
                let faces = self.settle_paint(tile, radius).unwrap_or(0);
                painted.unwrap_or(0) > 0 || scattered > 0 || faces > 0
            }
            Tab::Elevation => {
                let sampled = self.level_at(tile).filter(|_| brush.sampling);
                let level = sampled.unwrap_or(brush.shown_level()).clamp(LEVEL_MIN, LEVEL_MAX);
                self.elevate(tile, (radius, level), brush.mode)
            }
            _ => false,
        };
        assert!(radius <= 6, "a brush of the original's");
        assert!(!done || matches!(brush.tab, Tab::Terrain | Tab::Elevation), "a brush tab");
        done
    }

    /// The tile under frame point `at`, if the map is there; with `water` the sea's surface
    /// stands over the ground below it, as placing a unit or a wall asks.
    fn tile_under(
        &mut self,
        camera: &view::scene::Camera,
        at: (i32, i32),
        water: bool,
    ) -> Option<(u32, u32)> {
        let map = self.world.map().ok()?;
        let (size, at) = (self.view.size(), self.view.pixel(at));
        let (x, y) = select::ground_under(&map, camera, (size, at), water)?;
        let tile = (u32::from(x), u32::from(y));
        assert!(tile.0 < 1 << 16 && tile.1 < 1 << 16, "a tile");
        assert!(map.side() > 0, "a map with tiles");
        Some(tile)
    }
}

/// Typing into the triggers tab: a character appends, Backspace takes the last back, Return writes the text into the scenario, Escape drops it; whether the map
/// changed (never).
fn type_text(event: &Event, editing: &mut Editing, brush: &mut Brush) -> bool {
    let numeric = matches!(brush.trigger.typing, Some((trigger_form::Text::Number(_), _)));
    let Some((_, typed)) = brush.trigger.typing.as_mut() else { return false };
    match *event {
        Event::Text(c) if !c.is_control() && typed.len() < 1 << 14 => {
            if !numeric || c.is_ascii_digit() {
                typed.push(c);
            }
            editing.type_trigger_name(&mut brush.trigger);
        }
        Event::KeyDown(KEY_BACKSPACE) | Event::KeyRepeat(KEY_BACKSPACE) => {
            typed.pop();
            editing.type_trigger_name(&mut brush.trigger);
        }
        Event::KeyDown(KEY_ESCAPE) => brush.trigger.typing = None,
        Event::KeyDown(KEY_RETURN) => {
            editing.type_trigger_text(&mut brush.trigger);
        }
        _ => {}
    }
    assert!(brush.trigger.typing.as_ref().is_none_or(|(_, t)| t.len() <= 1 << 14), "bounded");
    assert!(brush.tab == Tab::Triggers || brush.trigger.typing.is_none(), "its own tab");
    false
}

/// A press on the triggers tab; after a field press the object page refreshes from its record,
/// which rebuilds a default name (`EESETSObject` 0058281d).
fn trigger_press(
    press: trigger_form::Press,
    editing: &mut Editing,
    brush: &mut Brush,
    words: &Words,
) -> bool {
    if let trigger_form::Press::UnitLine(line) = press {
        // A line of the Selected Units list centres the camera on its unit
        // (`EESEEObjectUnitSelect::ProcessEvent` 00560115), or on the outermost unit that
        // holds it (00401fa1), a camera object's on its own view.
        let classes = editing.unit_classes();
        let name = |id: u32| classes.get(&id).map(|class| words.class_name(*class));
        let unit = editing.selected_unit_at(&brush.trigger, line, &name);
        if let Some(view) = unit.and_then(|id| editing.camera_view(id)) {
            brush.camera_to = Some(CameraTo::View(view));
        } else if let Some(at) = unit.and_then(|id| editing.drawn(editing.holder(id))) {
            let point = (editing.placed[at].x, editing.placed[at].y);
            brush.camera_to = Some(CameraTo::Point(point));
        }
    }
    brush.trigger.players = editing.playing();
    let field = matches!(press, trigger_form::Press::Field(..) | trigger_form::Press::Choose(..));
    let changed = editing.press_trigger(press, &mut brush.trigger, &words.techs);
    if field && changed {
        let classes = editing.unit_classes();
        let name = |id: u32| classes.get(&id).map(|class| words.class_name(*class));
        let renamed = (&words.techs, &name as &dyn Fn(u32) -> Option<String>);
        editing.rename_default_object(&brush.trigger, (renamed.0, renamed.1, words.object_words()));
        editing.rename_default_statement(&brush.trigger, &words.techs);
    }
    choose_object_units(editing, brush);
    false
}

/// Puts the units of the object the triggers tab shows in the editor's selection, as
/// `EESETSObject::UpdateControlsFromData` 005822ec does each time it loads the page; any other
/// page has none chosen (the object page clears them as it hides, 00581960).
fn choose_object_units(editing: &Editing, brush: &mut Brush) {
    assert!(brush.tab == Tab::Triggers, "the trigger screen's");
    let units = editing.object_units(&brush.trigger).map(|(ids, _)| ids).unwrap_or_default();
    if units != brush.selection.ids() {
        brush.selection.clear();
        for id in units {
            if !brush.selection.contains(id) {
                brush.selection.add(id, editing.carries(id));
            }
        }
    }
    assert!(brush.trigger.pool() == triggers::Pool::Object || brush.selection.ids().is_empty());
}

/// The left button down on the map over the trigger screen: the object page on Select On Map
/// starts a box (its slot 16 at 00582d09 hands the press to the screen's `EESEUICTriggerSelectUnits`,
/// `StartMouseDragBox` 00643852), and the area page for a rectangle starts one at the tile under
/// the mouse (`EESETSArea::HandleMouse` 0056dccf), as nothing else does on this screen.
fn press_on_trigger_map(
    editing: &mut Editing,
    brush: &mut Brush,
    (camera, at): (&view::scene::Camera, (i32, i32)),
) {
    assert!(brush.tab == Tab::Triggers, "the trigger screen's map");
    (brush.lasso, brush.dragging) = (None, false);
    if editing.object_units(&brush.trigger).is_some_and(|(_, on_map)| on_map) {
        brush.lasso = Some(at);
    }
    // A point is taken as the button goes up, so its press waits for that.
    brush.pick_area = editing.area_pick(&brush.trigger).and_then(|pick| {
        let tile = editing.tile_under(camera, at, false);
        (pick.point || tile.is_some()).then(|| trigger_form::AreaPick {
            start: tile,
            end: tile.unwrap_or_default(),
            ..pick
        })
    });
    assert!(brush.lasso.is_none() || brush.pick_area.is_none(), "one page at a time");
}

/// The left button up over the trigger screen's map: a click or a box changes the selection and
/// with it the object's units and name (0058156a, 0058158b), and an area being drawn is set; a
/// point is where the button goes up.
fn release_on_trigger_map(
    editing: &mut Editing,
    brush: &mut Brush,
    (camera, at): (&view::scene::Camera, (i32, i32)),
    words: &Words,
) {
    assert!(brush.tab == Tab::Triggers, "the trigger screen's map");
    if let Some(mut pick) = brush.pick_area.take() {
        // Off the map's view a drag keeps its last corner, and a point is not taken.
        let at = if pick.point { editing.view.holds(at).then_some(at) } else { Some(at) };
        let tile = at.and_then(|at| {
            let held = editing.view.held(at);
            editing.tile_under(camera, held, false)
        });
        if pick.point {
            pick.start = tile;
        }
        pick.end = tile.unwrap_or(pick.end);
        editing.set_area(&brush.trigger, &pick);
    }
    if brush.lasso.is_some() {
        if !units::release(editing, brush, camera, at) {
            moving::forget_old_click(brush);
            let under = editing.unit_under(camera, at);
            match under.filter(|_| moving::clicked_twice(brush, under)) {
                Some(id) => _ = editing.choose_alike(brush, camera, id),
                None => editing.click_unit(brush, under),
            }
        }
        let ids = brush.selection.ids().to_vec();
        let classes = editing.unit_classes();
        let name = |id: u32| classes.get(&id).map(|class| words.class_name(*class));
        editing.use_selection(&brush.trigger, &ids, (&name, words.object_words()));
    }
    assert!(brush.lasso.is_none(), "the box ends");
    assert!(brush.pick_area.is_none(), "and the area");
}

/// While an area is drawn its far corner follows the tile under the mouse each frame, the map
/// moving under it too (`EESETSArea::Update` 0056d792).
fn follow_area(
    editing: &mut Editing,
    brush: &mut Brush,
    camera: &view::scene::Camera,
    mouse: (i32, i32),
) {
    let Some(mut pick) = brush.pick_area.filter(|pick| !pick.point) else { return };
    let held = editing.view.held(mouse);
    pick.end = editing.tile_under(camera, held, false).unwrap_or(pick.end);
    brush.pick_area = Some(pick);
    assert!(pick.start.is_some(), "a drag began on a tile");
    assert!(brush.tab == Tab::Triggers, "the area page's");
}

/// The players tab's other controls, each one step of the history.
fn players_action(action: Action, editing: &mut Editing, brush: &Brush, words: &Words) {
    let (page, template) = (brush.player_page, &brush.template);
    editing.edit(|e| match action {
        Action::Diplomacy(press) => e.press_diplomacy(press),
        Action::SetAll => e.set_all_players((page, template), &words.civilizations),
        _ => false,
    });
    assert!(template.index == 0, "the row of no player");
    assert!(brush.player < scenario::players::DIPLOMACY_SLOTS, "a player slot");
}

/// Shows `tab`: what was being typed or drawn on the one before ends, and the triggers tab
/// shows its page (`EESETriggerScreen::OnShow_0056ce77`).
fn show_tab(tab: Tab, editing: &mut Editing, brush: &mut Brush) {
    if brush.tab == Tab::Units && tab != Tab::Units {
        // `EESEUnit::OnHide_0058bd25` ends the placement and the move under way and clears
        // the selection (`ClearSelection` 0058f623, the cargo list hidden); the map's view
        // widens again (`map_view`).
        (brush.placing, brush.wall_start, brush.moving) = (None, None, None);
        brush.cargo_chosen = 0;
    }
    if tab != Tab::Units || brush.tab != Tab::Units {
        // The trigger screen's object page clears it as it hides too (00581960).
        brush.selection.clear();
    }
    (brush.lasso, brush.dragging, brush.pick_area) = (None, false, None);
    (brush.tab, brush.stroke, brush.typed) = (tab, None, None);
    if tab == Tab::Players {
        // The rows are filled again, and row 0 goes back to no civilization (0056a60b).
        brush.template.civilization.clear();
        brush.show_tech_player(editing);
    }
    brush.open = None;
    editing.finish_story(&mut brush.story);
    brush.trigger.typing = None;
    if tab == Tab::Story {
        brush.story.show(Path::new("."), &editing.localization());
    }
    if tab == Tab::Triggers {
        // `OnShow` 0056ce77 ticks the box and gives the screen its view.
        brush.hidden = false;
        editing.show_page(&mut brush.trigger);
        choose_object_units(editing, brush);
    }
    assert!(brush.tab == tab, "shown");
    assert!(tab == Tab::Units || brush.placing.is_none(), "placing only in its tab");
    assert!(brush.trigger.typing.is_none(), "nothing typed yet");
}

/// A press of one of the panel's controls; whether the map changed.
fn act(
    action: Action,
    editing: &mut Editing,
    brush: &mut Brush,
    (words, path): (&Words, &str),
) -> bool {
    if !matches!(action, Action::OpenBox(_) | Action::BoxLine(..) | Action::BoxScroll(_)) {
        // A press on anything else closes an open list.
        brush.open = None;
    }
    match action {
        Action::Tab(tab) => show_tab(tab, editing, brush),
        Action::Trigger(trigger_form::Press::CenterCamera) => {
            brush.camera_to = editing.area_center(&brush.trigger).map(CameraTo::Point);
        }
        Action::Trigger(press) => return trigger_press(press, editing, brush, words),
        Action::Story(press) => {
            let folder = Path::new(".").join(crate::saves::SCENARIOS_FOLDER);
            editing.press_story(press, &mut brush.story, (&folder, &words.story));
        }
        Action::Brush(size) => brush.size = size.min(tools::BRUSH_RADII.len() - 1),
        Action::Undo => return editing.step_back() && editing.forget_picks(brush),
        Action::Redo => return editing.step_forward() && editing.forget_picks(brush),
        Action::OpenBox(_) | Action::BoxLine(..) | Action::BoxScroll(_) => {
            box_action(&action, editing, brush, words);
        }
        Action::MapKind(kind) => brush.map.kind = kind,
        Action::MapSeed => brush.map.typing = true,
        Action::MapNumber(at) => brush.map.typing_number = Some(usize::from(at)),
        Action::PickTerrain(terrain) => {
            brush.terrain =
                words.sorted.iter().copied().find(|t| *t == terrain).unwrap_or(brush.terrain);
            // The colour list follows the type chosen: each line starts on its terrain's own
            // colour type (`EEUIFSETerrain` 0059b710 sets line `+0x18` to the list index of
            // the terrain's `+0x68`, and the form selects the first line's at the end).
            brush.colour = None;
            editing.show_lines(brush, words);
        }
        Action::TerrainScroll(which, by) => {
            use terrain_list::{Which, scrolled};
            let tops = &mut brush.tops;
            match which {
                Which::Terrain => tops.terrain = scrolled(tops.terrain, by, words.sorted.len()),
                Which::Colour => tops.colour = scrolled(tops.colour, by, words.colours.len()),
            }
        }
        Action::PickColour(kind) => {
            brush.colour = words.colours.iter().find(|(t, _)| *t == kind).map(|(t, _)| *t);
        }
        Action::LevelAt(level) => brush.take_level(level),
        Action::Elevation(mode) => brush.mode = mode,
        Action::CreateMap => return create_map(editing, brush, words),
        Action::Save => brush.asked = Asked::Save,
        Action::Load => brush.asked = Asked::Load,
        Action::Exit => brush.exit_asked = true,
        Action::CivBuilder => brush.builder_asked = true,
        Action::HideUi => brush.hidden = !brush.hidden,
        Action::Test => test_play(editing, path),
        Action::QuickSave | Action::QuickLoad | Action::SaveTriggers | Action::LoadTriggers => {
            return file_action(&action, editing, brush, path);
        }
        Action::Move => {
            brush.moving = Some(units::first_drawn(editing, brush).map(|at| editing.ids[at]));
        }
        Action::Copy => brush.adding = Some(units::first_drawn(editing, brush)),
        Action::Delete => return editing.delete_selection(brush, true),
        Action::CargoLine(line) => brush.cargo_chosen = line,
        Action::RemoveCargo => {
            let lines = editing.cargo_lines(brush, &|class| words.class_name(class));
            return editing.remove_cargo(brush, &lines);
        }
        Action::Rotate(d) => editing.rotate_selection(brush, d),
        Action::UnitWorld(_)
        | Action::UnitFilter(_)
        | Action::UnitSort(_)
        | Action::UnitLine(_)
        | Action::UnitPick(_)
        | Action::Place => step_list(&action, brush, words),
        Action::PaintType(bulldozer) => brush.bulldozer = bulldozer,
        Action::Row(row, press) => player_pages::press((row, press), editing, brush, words),
        Action::Tech(press) => {
            brush.tech_held = techs_page::Held::start(press, brush.now);
            editing.press_tech_page(brush.player, press, (&mut brush.tech, &words.tech_page));
        }
        Action::Page(page) => {
            (brush.player_page, brush.open) = (page, None);
            if page == player_pages::Page::Techs {
                brush.show_tech_player(editing);
            }
        }
        other => players_action(other, editing, brush, words),
    }
    assert!(brush.size < tools::BRUSH_RADII.len(), "a brush that exists");
    false
}

/// The players chunk with a player in every slot, so that any may be put in use
/// (`scenario::blank::fill_players`): unchanged when the file has them all.
fn filled(players: Vec<u8>, root: &Path) -> Result<Vec<u8>, String> {
    use scenario::blank::{fill_players, filled_bytes};
    let problem = |e: scenario::Error| format!("players: {e:?}");
    let colours = crate::skirmish::colour_table(root)?;
    let mut out = vec![0u8; filled_bytes(&players).map_err(problem)? as usize];
    let length = fill_players(&players, &colours, &mut out).map_err(problem)?;
    let Some(length) = length else { return Ok(players) };
    out.truncate(length as usize);
    assert!(out.len() > players.len(), "players added");
    assert!(out.len() >= 12, "the chunk's counts at least");
    Ok(out)
}

/// A blank map (`EESEACreateBlankMap::BuildMap_005957f7`): flat, or with its heights from the
/// height file chosen when it reads (`height_file`), else flat.
fn blank_map(
    editing: &mut Editing,
    map: &map_page::Choice,
    (words, terrain): (&Words, u8),
) -> Result<(), String> {
    let sides = map.sides();
    let folder = editing.live.root().join(crate::saves::SCENARIOS_FOLDER).join(height_file::FOLDER);
    let picture = map.elevation_file(&words.map).and_then(|name| height_file::read(&folder, name));
    let Some(picture) = picture else { return editing.new_map(sides, terrain) };
    let scales = height_file::scales(map.numbers());
    let made = editing.map_from_picture((sides.0, terrain), &picture, scales)?;
    assert_eq!(made.0, sides.0, "the width chosen");
    assert!(picture.width > 0, "a picture read");
    Ok(())
}

/// Create Map (`ScenarioEditorCreateRandomMap_00593a23`): the blank or the random map the map
/// tab's radio asks for, the camera on its centre, or for a random map on the start the
/// generator gives the editor's player (`random::camera_of`); whether the map changed.
fn create_map(editing: &mut Editing, brush: &mut Brush, words: &Words) -> bool {
    editing.checkpoint();
    let mut start = None;
    let made = if brush.map.kind == map_page::Kind::Blank {
        let terrain = words.map.terrain(&brush.map);
        let made = blank_map(editing, &brush.map, (words, terrain))
            .and_then(|()| editing.scatter_map(terrain, time_seed()).map(|_| ()));
        // A seed is drawn over a blank map too, for the game's options.
        brush.map.take_seed(time_seed());
        made
    } else {
        let random = random::Random {
            map_type: u16::try_from(brush.map.map_type).unwrap_or(0),
            size: u8::try_from(brush.map.map_size).unwrap_or(0),
            seed: brush.map.take_seed(time_seed()),
        };
        assert!(random.size < crate::setup::SIZES, "a lobby size");
        editing.random_map(random).map(|(_, camera)| start = camera)
    };
    if let Err(error) = &made {
        eprintln!("create map: {error}");
    }
    brush.camera_to = start.or_else(|| editing.map_centre()).map(CameraTo::Point);
    assert!(!editing.undo.is_empty(), "undo brings the old map back");
    made.is_ok() && editing.forget_picks(brush)
}

impl Editing {
    /// Opens the scenario at `path` with `world` and `units` loaded from it.
    fn open(
        world: scene::World,
        units: &scene::Units,
        (root, path): (&Path, &str),
    ) -> Result<Editing, String> {
        let base = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        // As the original's loader takes it (0053db9c), which the editor opens a file through too.
        let parsed = scenario::Scenario::parse(&base).map_err(|e| format!("scenario: {e:?}"))?;
        parsed.check_dispatch().map_err(|e| format!("Load game file is corrupt: {e:?}"))?;
        let players = chunk_body(&base, scenario::ChunkKind::Players)?;
        let told = computer_seats::Told::of(&base, &players)?;
        let players = computer_seats::made(filled(players, root)?, &told, root)?;
        let (triggers, triggers_locked) = trigger_chunk(&base);
        let terrain_classes = world.terrain_classes();
        let mut editing = Editing {
            levelled: false,
            world,
            players,
            placed: units.placed.clone(),
            ids: units.ids.clone(),
            base,
            triggers,
            triggers_locked,
            looking: None,
            undo: Vec::new(),
            redo: Vec::new(),
            quick: None,
            kinds: Editing::load_kinds(root),
            classes: Vec::new(),
            terrain_classes,
            cliff_sets: world_builder::tables::cliff_sets(root).ok(),
            live: live::Live::new(root, units.by_class.clone(), units.animations.clone()),
            view: map_view::View::whole(crate::display::frame()),
        };
        editing.restore_cliffs()?;
        assert!(editing.placed.len() >= editing.ids.len(), "every scenario unit is drawn");
        assert!(!editing.players.is_empty(), "a players chunk");
        Ok(editing)
    }

    /// Runs `edit` with the state before it kept for undo, which is dropped when it changes
    /// nothing.
    fn edit(&mut self, edit: impl FnOnce(&mut Editing) -> bool) {
        let before = self.undo.len();
        self.checkpoint();
        if !edit(self) {
            self.undo.pop();
        }
        assert!(self.undo.len() <= before + 1, "one state kept at most");
        assert!(self.redo.is_empty() || self.undo.len() == before, "an edit ends redo");
    }

    /// Forgets the units picked, which a new state may not have; always true, for chaining.
    fn forget_picks(&self, brush: &mut Brush) -> bool {
        (brush.moving, brush.adding, brush.removing) = (None, None, false);
        brush.selection.clear();
        assert!(brush.selection.ids().is_empty(), "nothing chosen");
        assert!(!brush.removing, "nothing armed");
        if brush.tab == Tab::Triggers {
            choose_object_units(self, brush);
        }
        true
    }

    /// The terrain type whose colours the brush paints with: the one picked, else the terrain's
    /// own.
    fn colour_at(&self, brush: &Brush) -> Option<u32> {
        let own = self.world.ground.types.get(usize::from(brush.terrain));
        let found = brush.colour.or(own.and_then(|t| u32::try_from(*t).ok()));
        assert!(brush.colour.is_none() || found == brush.colour, "the one picked");
        assert!(own.is_none_or(|t| *t < 0) || found.is_some(), "a terrain's own type");
        found
    }

    /// Scrolls the terrain tab's lists so that the terrain and the colour chosen are in view.
    fn show_lines(&self, brush: &mut Brush, words: &Words) {
        let (terrains, colours) = (&words.sorted, &words.colours);
        if let Some(at) = terrains.iter().position(|t| *t == brush.terrain) {
            brush.tops.terrain = terrain_list::into_view(brush.tops.terrain, at, terrains.len());
        }
        let chosen = self.colour_at(brush);
        if let Some(at) = colours.iter().position(|(kind, _)| Some(*kind) == chosen) {
            brush.tops.colour = terrain_list::into_view(brush.tops.colour, at, colours.len());
        }
        assert!(brush.tops.terrain as usize <= terrains.len(), "a line of the list");
        assert!(brush.tops.colour as usize <= colours.len(), "a line of the list");
    }

    /// The panel's controls for the tab chosen, with what the scenario holds now.
    fn controls(&self, brush: &Brush, words: &Words) -> Vec<panel::Control> {
        let players = if matches!(brush.tab, Tab::Players | Tab::Units) {
            self.player_rows()
        } else {
            Vec::new()
        };
        let player_names: Vec<String> =
            players.iter().map(|row| format!("{}. {}", row.index, row.name)).collect();
        let unit = if brush.tab == Tab::Units { self.describe_selection(brush) } else { None };
        let triggers = if brush.tab == Tab::Triggers {
            let classes = self.unit_classes();
            let name = |id: u32| classes.get(&id).map(|class| words.class_name(*class));
            trigger_form::controls(
                self.triggers.as_deref(),
                &brush.trigger,
                &words.pages,
                (&words.techs, &name),
            )
        } else {
            Vec::new()
        };
        let mut diplomacy = Vec::new();
        if brush.tab == Tab::Players && brush.player_page == player_pages::Page::Diplomacy {
            let options = self.game_options();
            diplomacy_page::controls(&players, options, &words.diplomacy, &mut diplomacy);
        }
        let story = if brush.tab == Tab::Story {
            let texts = std::array::from_fn(|slot| self.story(u32::try_from(slot).expect("seven")));
            story_page::controls(&texts, &brush.story, &words.story)
        } else {
            Vec::new()
        };
        let name = |t: u8| words.terrains.get(usize::from(t)).map_or("", String::as_str);
        let cargo = if brush.tab == Tab::Units && brush.selection.cargo_shown() {
            let lines = self.cargo_lines(brush, &|class| words.class_name(class));
            let chosen = cargo::chosen_after(brush.cargo_chosen, lines.len());
            Some((lines.into_iter().map(|l| l.name).collect::<Vec<_>>(), chosen))
        } else {
            None
        };
        let colour_at = self.colour_at(brush);
        let terrains: Vec<(u8, String)> =
            words.sorted.iter().map(|t| (*t, name(*t).to_owned())).collect();
        let techs_off = (brush.tab == Tab::Players
            && brush.player_page == player_pages::Page::Techs)
            .then(|| self.techs_off(brush.player))
            .flatten();
        let shown = panel::Shown {
            captions: &words.captions,
            brush: brush.size,
            colour_rows: &terrain_list::rows(&words.colours, brush.tops.colour),
            colour_at,
            terrain_captions: &words.terrain_captions,
            level: brush.shown_level(),
            elevation: brush.mode,
            map: (&brush.map, &words.map),
            open: brush.open,
            hide_ui: (&words.hide_ui, brush.hidden),
            units: units_page::Page {
                captions: &words.unit_captions,
                filter: brush.filter,
                owner: brush.owner,
                sort: brush.sort,
                players: &player_names,
                player: usize::from(brush.owner.saturating_sub(1)),
                open: brush.open,
                rows: &unit_rows(brush, words),
                at: brush.unit_line,
                unit: unit.as_deref(),
                armed: brush.armed(),
                facing: brush.facing,
                cargo: cargo.as_ref().map(|(lines, chosen)| (&lines[..], *chosen)),
            },
            bulldozer: brush.bulldozer,
            players: &players,
            player: brush.player,
            player_page: brush.player_page,
            tech_choice: brush.tech,
            techs: &words.tech_page,
            techs_off: techs_off.as_ref(),
            typed: &brush.typed,
            template: &brush.template,
            player_lists: &words.player_lists,
            triggers: &triggers,
            story: &story,
            diplomacy: &diplomacy,
            terrain_rows: &terrain_list::rows(&terrains, brush.tops.terrain),
            terrain_at: brush.terrain,
            max_players: self.max_players(),
            raise_lower: &words.raise_lower,
        };
        let controls = panel::controls(brush.tab, &shown);
        assert!(controls.len() >= panel::TABS.len(), "the tab row at least");
        assert!(!words.terrains.is_empty(), "terrains to name");
        controls
    }

    /// Drawn unit `at` as the units tab names it: its id, class and owner.
    fn describe(&self, at: usize) -> Option<String> {
        let id = *self.ids.get(at)?;
        let mut found = None;
        let _ = scenario::players::read(&self.players, &mut |_| {}, &mut |u| {
            if u.unit_id == id {
                found = Some(format!("Unit {id}: class {}, player {}", u.class_id, u.owner));
            }
        });
        assert!(at < self.ids.len(), "a unit of the scenario");
        assert!(found.as_ref().is_none_or(|f| f.starts_with("Unit")), "a description");
        found
    }

    /// Each unit's class, by id, from the players chunk.
    fn unit_classes(&self) -> std::collections::BTreeMap<u32, u32> {
        let mut classes = std::collections::BTreeMap::new();
        let _ = scenario::players::read(&self.players, &mut |_| {}, &mut |u| {
            classes.insert(u.unit_id, u.class_id);
        });
        assert!(classes.len() < 1 << 24, "a bounded table");
        assert!(!self.players.is_empty(), "a players chunk");
        classes
    }

    /// The scenario's text `slot` (the header's; 5 is the briefing).
    fn story(&self, slot: u32) -> String {
        let parsed = scenario::Scenario::parse(&self.base).ok();
        let text = parsed
            .and_then(|p| p.header.texts.get(slot as usize).map(|t| triggers::latin(t)))
            .unwrap_or_default();
        assert!(text.len() <= self.base.len(), "from the file");
        assert!(!self.base.is_empty(), "a scenario");
        text
    }

    /// Sets the scenario's text `slot` to `text`, in the header and in the scenario chunk's
    /// copy (`FUN_005b56ca` reads the same seven texts in both), as one edit; whether it took.
    fn set_story(&mut self, slot: u32, text: &str) -> bool {
        let before = self.undo.len();
        self.edit(|editing| editing.write_story(slot, text));
        assert!(slot < 7, "one of the seven texts");
        assert!(self.undo.len() <= before + 1, "one step at most");
        self.story(slot) == triggers::latin(&triggers::bytes_of(text))
    }

    /// [`Self::set_story`] with the history left to the caller.
    fn write_story(&mut self, slot: u32, text: &str) -> bool {
        let bytes = triggers::bytes_of(text);
        let Ok(parsed) = scenario::Scenario::parse(&self.base) else { return false };
        let mut header = vec![0u8; parsed.header_bytes.len() + bytes.len() + 8];
        let Ok(length) = scenario::set_header_text(parsed.header_bytes, slot, &bytes, &mut header)
        else {
            return false;
        };
        header.truncate(length as usize);
        let mut file = vec![0u8; self.base.len() + bytes.len() + 8];
        let Ok(length) = scenario::replace_header(&self.base, &header, &mut file) else {
            return false;
        };
        file.truncate(length as usize);
        let chunk = self.triggers.as_ref().and_then(|_| {
            self.rewritten_triggers(
                |_| bytes.clone(),
                |l, t| {
                    l.summary.texts[slot as usize] = t;
                    true
                },
            )
        });
        self.base = file;
        if chunk.is_some() {
            self.triggers = chunk;
        }
        assert!(slot < 7, "one of the seven texts");
        assert!(!self.base.is_empty(), "a scenario");
        true
    }
}

/// The scenario chunk of `file`, unpacked, when it is at the version the reader reads; and
/// whether there is one at another version (kept as it is, not edited).
fn trigger_chunk(file: &[u8]) -> (Option<Vec<u8>>, bool) {
    let Ok(parsed) = scenario::Scenario::parse(file) else { return (None, false) };
    let found = parsed.chunks().flatten().find(|c| c.kind == scenario::ChunkKind::Scenario);
    let Some(chunk) = found else { return (None, false) };
    let format = (scenario::triggers::FORMAT_MAJOR, scenario::triggers::FORMAT_MINOR);
    let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
    let readable = (chunk.major, chunk.minor) == format
        && chunk.read_into(&mut body).is_ok()
        && triggers::Lists::read(&body).is_ok();
    assert!(chunk.kind == scenario::ChunkKind::Scenario, "the scenario chunk");
    assert!(!readable || !body.is_empty(), "a body read");
    if readable { (Some(body), false) } else { (None, true) }
}

/// The unpacked body of the first chunk of kind `kind` in the scenario file `bytes`.
fn chunk_body(bytes: &[u8], kind: scenario::ChunkKind) -> Result<Vec<u8>, String> {
    let parsed = scenario::Scenario::parse(bytes).map_err(|e| format!("scenario: {e:?}"))?;
    let chunk = parsed.chunks().flatten().find(|c| c.kind == kind).ok_or("no such chunk")?;
    let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
    chunk.read_into(&mut body).map_err(|e| format!("{kind:?}: {e:?}"))?;
    assert_eq!(body.len(), chunk.unpacked_bytes() as usize, "unpacked whole");
    assert!(chunk.kind == kind, "the chunk asked for");
    Ok(body)
}

/// Escape: drops the move, removal or addition under way, if any; it never leaves the editor.
fn cancel(brush: &mut Brush) {
    let armed = brush.moving.is_some() || brush.removing || brush.adding.is_some();
    (brush.moving, brush.removing, brush.adding) = (None, false, None);
    brush.placing = None;
    if armed {
        println!("cancelled");
    }
    assert!(brush.moving.is_none() && brush.adding.is_none(), "nothing under way");
    assert!(!brush.removing, "no removal armed");
}

/// The way a key of the rotation's button turns the units as it goes up: comma one way, period the
/// other (DirectInput 0x33 and 0x34; `EEUIFSEBRotation::UpdateKeyboard` 0058a4f8 presses the button
/// as the key goes down and lets it go, which is its click, as the key comes up).
fn turn_key(key: platform::Key) -> Option<i32> {
    let step = match platform::scan_code(key) {
        Some(0x33) => Some(-1),
        Some(0x34) => Some(1),
        _ => None,
    };
    assert!(step.is_none_or(|s: i32| s.abs() == 1), "a step at a time");
    step
}

/// A key changes the brush or the tab, arms a unit edit, steps through the history, or saves;
/// whether the map changed.
fn choose(
    brush: &mut Brush,
    key: char,
    words: &Words,
    (editing, path): (&mut Editing, &str),
) -> bool {
    let terrains = u8::try_from(words.terrains.len().clamp(1, 256) - 1).expect("clamped");
    match key {
        // The rotation's keys turn the units as they go up (`turn_key`).
        ',' | '.' if brush.tab == Tab::Units => {}
        '<' | ',' => brush.take_level(brush.shown_level() - 1),
        '>' | '.' => brush.take_level(brush.shown_level() + 1),
        'w' => {
            brush.mode = match brush.mode {
                Mode::Land => Mode::Water,
                Mode::Water => Mode::Paths,
                Mode::Paths => Mode::Land,
            };
        }
        'm' => brush.moving = Some(None),
        'x' => brush.removing = true,
        'a' => brush.adding = Some(None),
        'z' => return act(Action::Undo, editing, brush, (words, path)),
        'y' => return act(Action::Redo, editing, brush, (words, path)),
        '1'..='7' => show_tab(panel::TABS[key as usize - '1' as usize].0, editing, brush),
        's' => return act(Action::Save, editing, brush, (words, path)),
        'p' => test_play(editing, path),
        't' | 'T' => brush.grid = view::terrain_grid::stepped(brush.grid, brush.shift),
        _ => return false,
    }
    assert!(!path.is_empty(), "a scenario to save");
    assert!(key != 'm' || brush.moving == Some(None), "a move armed");
    assert!(key != 'a' || brush.adding == Some(None), "an addition armed");
    assert!((LEVEL_MIN..=LEVEL_MAX).contains(&brush.level), "a level the brush takes");
    assert!(brush.terrain <= terrains, "a terrain of the database");
    false
}

/// A click on the map: while a unit edit is armed, picks a unit then places or removes it; in
/// the units tab otherwise it chooses the unit under the mouse. Whether the map changed.
fn apply(
    editing: &mut Editing,
    camera: &view::scene::Camera,
    brush: &mut Brush,
    (button, at): (Button, (i32, i32)),
) -> bool {
    // Placing picks the water (`EESEUnit::Update` 0058b9f4 asks with the flag, the brushes without).
    let water = brush.tab == Tab::Units && button == Button::Left;
    let Some(tile) = editing.tile_under(camera, at, water) else { return false };
    moving::forget_old_click(brush);
    let picks = brush.tab == Tab::Units || !brush.armed().is_empty();
    let under = if button == Button::Left && picks { editing.unit_under(camera, at) } else { None };
    if brush.removing && button == Button::Left {
        brush.removing = false;
        if let Some(id) = under {
            editing.delete_chosen(brush, &[id]);
        }
        assert!(!brush.removing, "one removal a press");
        return false;
    }
    if let (Some(adding), Button::Left) = (brush.adding, button) {
        brush.adding = match adding {
            None => under.and_then(|id| editing.drawn(id)).map(Some),
            Some(picked) => {
                editing.edit(|e| e.add(picked, tile));
                None
            }
        };
        assert!(!matches!(brush.adding, Some(None)), "a click advances the addition");
        return false;
    }
    if let (Some(moving), Button::Left) = (brush.moving, button) {
        brush.moving = match moving {
            None => under.map(Some),
            Some(held) => {
                let mut down = None;
                editing.edit(|e| {
                    down = e.put_unit_down(held, (tile, under));
                    down.is_some()
                });
                if let Some(carrier) = down.flatten().filter(|c| !brush.selection.contains(*c)) {
                    brush.selection.add(carrier, true);
                }
                // Where its ghost is not placeable the unit stays held (00597826).
                if down.is_some() { None } else { Some(Some(held)) }
            }
        };
        assert!(!matches!(brush.moving, Some(None)), "a click advances the move");
        return false;
    }
    if let (Some(class), Button::Left, Tab::Units) = (brush.placing, button, brush.tab) {
        let (owner, facing) = (brush.owner, brush.facing);
        match brush.builder {
            placing::Builder::Unit => {
                // The unit under the mouse is a carrier the new unit may board.
                let mut aboard = None;
                editing.edit(|e| {
                    let placed = e.place_pending((owner, class), (tile, under), facing);
                    aboard = placed.and_then(|(_, carrier)| carrier);
                    placed.is_some()
                });
                // A carrier boarded joins the selection, whose cargo list then shows the new
                // passenger (`EESEAPlaceUnit::Execute`: `AddToSelection` when not chosen,
                // `UpdateSelection`).
                if let Some(carrier) = aboard.filter(|c| !brush.selection.contains(*c)) {
                    brush.selection.add(carrier, true);
                }
            }
            placing::Builder::Gate => {
                editing.edit(|e| e.place_gate((owner, class), tile).is_some())
            }
            // The first click starts the wall; each one after draws it from the last and starts
            // the next there (`EEUIBuildWall::Update`).
            placing::Builder::Wall => {
                if let Some(start) = brush.wall_start {
                    editing.edit(|e| e.place_wall((owner, class), (start, tile)) > 0);
                }
                brush.wall_start = Some(tile);
            }
        }
        return false;
    }
    let choosing = button == Button::Left && brush.tab == Tab::Units;
    if choosing && !editing.pick_up(brush, under) {
        editing.click_unit(brush, under);
    }
    assert!(tile.0 < 1 << 16 && tile.1 < 1 << 16, "a tile");
    assert!(brush.placing.is_none(), "a placement has its own click");
    false
}

impl Editing {
    /// The drawn unit nearest the centre of `tile`, within [`PICK_TILES`], for tests that want
    /// one near a tile; the editor's clicks take [`Editing::unit_under`].
    #[cfg(test)]
    fn pick(&self, (x, y): (u32, u32)) -> Option<usize> {
        #[allow(clippy::cast_precision_loss, reason = "small maps")]
        let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
        let distance = |p: &scene::Placed| (p.x - cx).powi(2) + (p.y - cy).powi(2);
        let picked = self
            .placed
            .iter()
            .take(self.ids.len())
            .enumerate()
            .filter(|(_, p)| distance(p) <= PICK_TILES * PICK_TILES)
            .min_by(|a, b| distance(a.1).total_cmp(&distance(b.1)))
            .map(|(at, _)| at);
        assert!(picked.is_none_or(|at| at < self.ids.len()), "a unit of the scenario");
        assert!(picked.is_none_or(|at| self.ids[at] >> 24 < 17), "an id with an owner's byte");
        assert!(self.placed.len() >= self.ids.len(), "every scenario unit is drawn");
        picked
    }

    /// Removes drawn unit `at` from the players chunk (its entry left empty) and the drawing.
    #[cfg(test)]
    fn remove(&mut self, at: usize) {
        let id = self.ids[at];
        let deleted = self.delete(&[id]);
        assert!(deleted >= 1, "the unit and any it carried");
        assert!(!self.ids.contains(&id), "out of the drawing");
    }

    /// Adds a unit like drawn unit `at` (its class, for its owner) on `tile`, in the players
    /// chunk and in the drawing, where it is drawn as the unit copied is; whether it was added.
    fn add(&mut self, at: usize, (x, y): (u32, u32)) -> bool {
        assert!(at < self.ids.len(), "a unit of the scenario to copy");
        let id = self.ids[at];
        let mut class = None;
        let _ = scenario::players::read(&self.players, &mut |_| {}, &mut |u| {
            if u.unit_id == id {
                class = Some((u.owner, u.class_id));
            }
        });
        let (Some(unit), Ok(x), Ok(y)) = (class, i32::try_from(x), i32::try_from(y)) else {
            return false;
        };
        let mut out = vec![0u8; self.players.len() + (1 << 16)];
        let ids_before = self.ids.len();
        let added = scenario::players::add_unit(&self.players, unit, (x, y), &mut out);
        let Ok(Some(added)) = added else { return false };
        out.truncate(added.length as usize);
        self.players = out;
        #[allow(clippy::cast_precision_loss, reason = "small maps")]
        let drawn = scene::Placed { x: x as f32 + 0.5, y: y as f32 + 0.5, ..self.placed[at] };
        // The scenario's units come first in the drawing, in the order of their ids.
        self.placed.insert(self.ids.len(), drawn);
        self.ids.push(added.unit_id);
        assert_eq!(self.placed[self.ids.len() - 1].x, drawn.x, "drawn where it was put");
        assert!(added.unit_id >> 24 < 17, "an owner's number in the top byte");
        println!("unit {} of class {} added for player {}", added.unit_id, unit.1, unit.0);
        assert!(self.ids.len() == ids_before + 1, "one unit more");
        true
    }

    /// Moves drawn unit `at` to `tile` in the players chunk, and where it is drawn; whether it
    /// moved. The editor's own move is [`Editing::put_unit_down`].
    #[cfg(test)]
    fn place(&mut self, at: usize, (x, y): (u32, u32)) -> bool {
        let placed = self.placed[at];
        #[allow(clippy::cast_possible_truncation, reason = "small maps")]
        let (from_x, from_y) = (placed.x.floor() as i64, placed.y.floor() as i64);
        let (dx, dy) = (i64::from(x) - from_x, i64::from(y) - from_y);
        let (Ok(dx), Ok(dy)) = (i32::try_from(dx), i32::try_from(dy)) else { return false };
        assert!(dx.unsigned_abs() < 1 << 16 && dy.unsigned_abs() < 1 << 16, "a move on a map");
        let moved = scenario::players::move_unit(&mut self.players, self.ids[at], (dx, dy));
        if moved == Ok(true) {
            #[allow(clippy::cast_precision_loss, reason = "small moves")]
            let (mx, my) = (dx as f32, dy as f32);
            (self.placed[at].x, self.placed[at].y) = (placed.x + mx, placed.y + my);
        }
        assert!(at < self.ids.len(), "a unit of the scenario");
        assert!(self.placed[at].x.is_finite(), "drawn somewhere");
        moved == Ok(true)
    }
}

/// The map tab's file buttons, on files beside the scenario at `path`: whether the scenario
/// changed.
fn file_action(action: &Action, editing: &mut Editing, brush: &mut Brush, path: &str) -> bool {
    let directory = Path::new(path).parent().unwrap_or(Path::new(".")).to_path_buf();
    let report = |done: Result<String, String>| match done {
        Ok(what) => println!("{what}"),
        Err(error) => eprintln!("{error}"),
    };
    let changed = match action {
        Action::QuickSave => {
            report(editing.quick_save(&directory).map(|p| format!("quick saved {p}")));
            false
        }
        Action::QuickLoad => editing.quick_load() && editing.forget_picks(brush),
        Action::SaveTriggers => {
            let saved = editing.save_triggers_only(&directory);
            report(saved.map(|p| format!("saved the triggers in {}", p.display())));
            false
        }
        Action::LoadTriggers => {
            let loaded = editing.load_triggers_only(&directory);
            let ok = loaded.is_ok();
            report(loaded.map(|()| "loaded the triggers".to_string()));
            ok
        }
        _ => false,
    };
    assert!(!path.is_empty(), "a scenario");
    assert!(!changed || editing.undo.len() <= tools::UNDO_DEPTH, "a bounded history");
    changed
}

/// Writes the scenario being edited beside the original as `<name>.edited.scn`; returns where
/// (tests; the editor's Save asks for a name, `crate::editor_save`).
#[cfg(test)]
fn save(editing: &Editing, path: &str) -> Result<String, String> {
    let target = format!("{}.edited.scn", path.strip_suffix(".scn").unwrap_or(path));
    assert!(target != path, "never over the original");
    let saved = save_to(editing, &target)?;
    assert!(saved.ends_with(".edited.scn"), "beside the original");
    Ok(saved)
}

/// Where a test play writes the scenario as it stands: beside the original as
/// `<name>.test.scn`.
fn test_target(path: &str) -> String {
    let target = format!("{}.test.scn", path.strip_suffix(".scn").unwrap_or(path));
    assert!(target != path, "never over the original");
    assert!(target.ends_with(".test.scn"), "beside the original");
    target
}

/// The command line of a test play: the scenario file as a scenario to play, with the flag
/// that says the editor started it (`EEUIManager+0x13c`, which captions the options form's
/// Exit "Return to Editor": `crate::briefing::exit_caption`).
fn test_arguments(target: &str) -> Vec<String> {
    assert!(!target.is_empty(), "a file to play");
    let arguments = vec!["--scenario".to_owned(), target.to_owned(), "--from-editor".to_owned()];
    assert!(arguments.contains(&"--from-editor".to_owned()), "the editor's flag");
    arguments
}

/// Plays the scenario being edited as it stands: writes it beside the original
/// ([`test_target`]) and runs the game on it in a new run of this program, as the menus start
/// a game, and waits for it; the editor then goes on where it was. The original's editor is
/// itself a running game (`EEUIManager::StartScenarioEditor` 0065c75d sets `+0x13c`), whose
/// options form's Play Scenario starts another **[port: the editor here is its own window, so
/// the play is its own process]**.
fn test_play(editing: &Editing, path: &str) {
    let target = test_target(path);
    let started = save_to(editing, &target).and_then(|file| {
        let mut program = crate::failure::this_program().map_err(|e| e.to_string())?;
        let mut child = program.args(test_arguments(&file)).spawn().map_err(|e| e.to_string())?;
        child.wait().map_err(|e| e.to_string())
    });
    if let Err(error) = started {
        eprintln!("test play: {error}");
    }
}

/// Writes the scenario being edited to `target`, every chunk packed; returns where.
fn save_to(editing: &Editing, target: &str) -> Result<String, String> {
    let written = packed_file(editing)?;
    std::fs::write(target, &written).map_err(|e| format!("{target}: {e}"))?;
    assert!(!written.is_empty(), "a file");
    assert!(!target.is_empty(), "a path");
    Ok(target.to_string())
}

/// The map chunk as a save writes it: no player remembers what it had explored
/// (`EESEASaveScenario::Execute` 0059a706 runs `RTSMap::ResetExploredTiles` first).
fn saved_map(body: &[u8]) -> Result<Vec<u8>, String> {
    let mut saved = vec![0u8; body.len()];
    let length = scenario::explored::forget_explored(body, &mut saved)
        .map_err(|e| format!("the map: {e:?}"))?;
    saved.truncate(length as usize);
    assert!(!saved.is_empty() && saved.len() <= body.len(), "a map");
    assert!(scenario::map::Map::parse(&saved).is_ok(), "a map the game reads");
    Ok(saved)
}

/// The camera chunk a save writes: the point looked at (`BuildSaveGamePersistentList_0054020b`).
fn camera_chunk((x, y, z): (f32, f32, f32)) -> Result<Vec<u8>, String> {
    assert!(x.is_finite() && y.is_finite(), "a point the camera looked at");
    let mut body = vec![0u8; 12];
    let length = scenario::small::write_camera([x, y, z], &mut body)
        .map_err(|e| format!("the camera: {e:?}"))?;
    assert_eq!(length as usize, body.len(), "three floats");
    Ok(body)
}

/// The scenario being edited as a file: the file it came from (or the new map's) with its
/// map, players and scenario chunks replaced by the edited ones, every chunk packed.
fn packed_file(editing: &Editing) -> Result<Vec<u8>, String> {
    let path = "the scenario";
    let parsed = scenario::Scenario::parse(&editing.base).map_err(|e| format!("{path}: {e:?}"))?;
    let mut bodies = Vec::new();
    assert!(!editing.world.map_chunk().is_empty(), "an edited map");
    assert!(!editing.players.is_empty(), "an edited players chunk");
    for chunk in parsed.chunks() {
        let chunk = chunk.map_err(|e| format!("{e:?}"))?;
        let body = match (chunk.kind, &editing.triggers) {
            (scenario::ChunkKind::Map, _) => saved_map(editing.world.map_chunk())?,
            (scenario::ChunkKind::Players, _) => editing.players.clone(),
            (scenario::ChunkKind::Scenario, Some(triggers)) => triggers.clone(),
            (scenario::ChunkKind::Camera, _) if editing.looking.is_some() => {
                camera_chunk(editing.looking.expect("some"))?
            }
            _ => {
                let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
                chunk.read_into(&mut body).map_err(|e| format!("{e:?}"))?;
                body
            }
        };
        bodies.push((chunk, body));
    }
    // A scenario that had no triggers gets the chunk the triggers tab made, after the others
    // **[guess: where the original's own new maps put it is not read]**.
    let has_scenario = bodies.iter().any(|(c, _)| c.kind == scenario::ChunkKind::Scenario);
    if let (Some(triggers), false) = (&editing.triggers, has_scenario) {
        let (major, minor) = (scenario::triggers::FORMAT_MAJOR, scenario::triggers::FORMAT_MINOR);
        let chunk =
            scenario::Chunk { major, minor, kind: scenario::ChunkKind::Scenario, body: &[] };
        bodies.push((chunk, triggers.clone()));
    }
    let stored: Vec<scenario::Chunk<'_>> =
        bodies.iter().map(|(c, b)| scenario::Chunk { body: b, ..*c }).collect();
    let needed =
        4 + parsed.header_bytes.len() + bodies.iter().map(|(_, b)| 16 + b.len()).sum::<usize>();
    // Packed as the game packs its chunks; a stream can outgrow its body by an eighth.
    let mut written = vec![0u8; needed * 2 + 4096];
    let length = scenario::write_packed(parsed.header_bytes, &stored, &mut written)
        .map_err(|e| format!("writing: {e:?}"))?;
    assert_eq!(stored.len(), bodies.len(), "a chunk per body");
    assert!(length as usize <= written.len(), "inside the buffer");
    written.truncate(length as usize);
    Ok(written)
}

/// The scenario `file` with its chunk of `kind`, if it has one, holding `body` instead, packed as
/// [`packed_file`] packs.
fn with_chunk(file: &[u8], kind: scenario::ChunkKind, body: &[u8]) -> Result<Vec<u8>, String> {
    let parsed = scenario::Scenario::parse(file).map_err(|e| format!("the scenario: {e:?}"))?;
    let mut bodies = Vec::new();
    for chunk in parsed.chunks() {
        let chunk = chunk.map_err(|e| format!("{e:?}"))?;
        let own = if chunk.kind == kind {
            body.to_vec()
        } else {
            let mut own = vec![0u8; chunk.unpacked_bytes() as usize];
            chunk.read_into(&mut own).map_err(|e| format!("{e:?}"))?;
            own
        };
        bodies.push((chunk, own));
    }
    let stored: Vec<scenario::Chunk<'_>> =
        bodies.iter().map(|(c, b)| scenario::Chunk { body: b, ..*c }).collect();
    let needed =
        4 + parsed.header_bytes.len() + bodies.iter().map(|(_, b)| 16 + b.len()).sum::<usize>();
    let mut written = vec![0u8; needed * 2 + 4096];
    let length = scenario::write_packed(parsed.header_bytes, &stored, &mut written)
        .map_err(|e| format!("writing: {e:?}"))?;
    written.truncate(length as usize);
    assert!(!written.is_empty(), "a file");
    assert_eq!(stored.len(), bodies.len(), "a chunk per body");
    Ok(written)
}

#[cfg(test)]
mod tests;
