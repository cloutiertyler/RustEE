//! The editor's tools on a copy of the user's Waterloo (skipped without the user's files): each
//! edit is written with `save` and read back from the file; and the panel's layout, without
//! them.

use super::combos::TechLists;
use super::panel::{self, Action, Tab};
use super::{Editing, save};
use std::path::{Path, PathBuf};

pub(super) fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Writes `pixels`, a frame of `size`, to `game/compare/` as the BMP `name`.
pub(super) fn write_picture(name: &str, size: (u32, u32), pixels: &[u32]) {
    let target = root().join("game/compare");
    std::fs::create_dir_all(&target).unwrap();
    #[allow(clippy::cast_possible_truncation, reason = "a channel's byte")]
    let mut rgb: Vec<[u8; 3]> =
        pixels.iter().map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
    let image = view::Image { width: size.0, height: size.1, pixels: &mut rgb };
    let mut out = vec![0u8; view::bmp_bytes(size.0, size.1) as usize];
    let length = view::write_bmp(&image, &mut out);
    std::fs::write(target.join(name), &out[..length]).unwrap();
}

/// A copy of Waterloo named for `test`, opened for editing, or none without the user's files.
pub(super) fn waterloo(test: &str) -> Option<(Editing, PathBuf)> {
    let original =
        root().join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
    if !original.exists() {
        return None;
    }
    let copy =
        std::env::temp_dir().join(format!("empire-earth-editor-{test}-{}.scn", std::process::id()));
    std::fs::copy(&original, &copy).unwrap();
    let path = copy.to_str().unwrap();
    let world = crate::scene::World::load(&root(), path).unwrap();
    let units = crate::scene::Units::from_path(&root(), path).unwrap();
    Some((Editing::open(world, &units, (&root(), path)).unwrap(), copy))
}

/// Saves `editing` beside `copy`, removes both files, and returns the saved file's chunks.
pub(super) fn saved_chunks(editing: &Editing, copy: &Path) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let saved = save(editing, copy.to_str().unwrap()).unwrap();
    let bytes = std::fs::read(&saved).unwrap();
    let map = super::chunk_body(&bytes, scenario::ChunkKind::Map).unwrap();
    let players = super::chunk_body(&bytes, scenario::ChunkKind::Players).unwrap();
    std::fs::remove_file(&saved).unwrap();
    std::fs::remove_file(copy).unwrap();
    (map, players, bytes)
}

/// The terrain of every tile of a map chunk, by `(x, y)`.
pub(super) fn terrains(map: &[u8]) -> std::collections::BTreeMap<(u32, u32), u8> {
    let mut all = std::collections::BTreeMap::new();
    scenario::map::Map::parse(map).unwrap().terrain(&mut |t| {
        all.insert((t.x, t.y), t.terrain);
    });
    all
}

/// With the user's data, a copy of Waterloo painted on one tile, raised on another and with
/// one unit moved three tiles east and another removed is saved beside it, and reads back with
/// the tile's new terrain, the raised vertex at the level's height, the unit on its new tile
/// and the other gone.
#[test]
fn the_editor_paints_raises_moves_and_saves() {
    let Some((mut editing, copy)) = waterloo("moves") else { return };
    let side = editing.world.map().unwrap().side();
    let middle = side / 2;
    assert!(editing.world.paint((middle, middle), 3).unwrap(), "a tile on the map");
    let mode = scenario::elevation::Mode::Land;
    editing.world.elevate((middle + 6, middle), (2, 6), mode).unwrap();
    let first = editing.placed[0];
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a tile")]
    let tile = (first.x as u32, first.y as u32);
    let picked = editing.pick(tile).unwrap();
    let moved_id = editing.ids[picked];
    let start = editing.placed[picked];
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a tile")]
    let target = (start.x as u32 + 3, start.y as u32);
    assert!(editing.place(picked, target), "moved");
    let gone_id = editing.ids[if picked == 0 { 1 } else { 0 }];
    let gone_at = editing.ids.iter().position(|id| *id == gone_id).unwrap();
    editing.remove(gone_at);
    assert!(!editing.ids.contains(&gone_id), "removed from the drawing");
    let (map, players, _) = saved_chunks(&editing, &copy);
    assert_eq!(terrains(&map).get(&(middle, middle)), Some(&3), "the painted tile");
    let mut raised = None;
    scenario::map::Map::parse(&map).unwrap().vertices(&mut |v| {
        if (v.x, v.y) == (middle + 6, middle) {
            raised = Some(v.height);
        }
    });
    assert_eq!(raised, Some(6.0 * scenario::elevation::SCALE / 2.0), "the dab's height");
    let (mut found, mut still) = (None, false);
    scenario::players::read(&players, &mut |_| {}, &mut |u| {
        if u.unit_id == moved_id {
            found = Some((u.tile_x, u.tile_y));
        }
        still |= u.unit_id == gone_id;
    })
    .unwrap();
    #[allow(clippy::cast_possible_truncation, reason = "a tile")]
    let expected = (start.x.floor() as i32 + 3, start.y.floor() as i32);
    assert_eq!(found, Some(expected), "the unit on its new tile");
    assert!(!still, "the removed unit is not saved");
}

/// With the user's data, the Medium brush (radius 4) paints the 9 by 9 square around a tile and
/// nothing else, which the saved file reads back; undo takes the square back to the map as it
/// was, byte for byte, and redo brings it again.
#[test]
fn the_brush_paints_its_square_and_undo_takes_it_back() {
    let Some((mut editing, copy)) = waterloo("brush") else { return };
    let before = editing.world.map_chunk().to_vec();
    let middle = editing.world.map().unwrap().side() / 2;
    let terrain = 5;
    editing.checkpoint();
    let radius = super::tools::BRUSH_RADII[2];
    assert_eq!(editing.paint_square((middle, middle), radius, terrain), 81, "nine by nine");
    let painted = editing.world.map_chunk().to_vec();
    assert!(editing.step_back(), "a state to go back to");
    assert_eq!(editing.world.map_chunk(), &before[..], "undo restores the map");
    assert!(!editing.step_back(), "only one edit to undo");
    assert!(editing.step_forward(), "a state to bring back");
    assert_eq!(editing.world.map_chunk(), &painted[..], "redo paints it again");
    let (map, _, _) = saved_chunks(&editing, &copy);
    let (old, new) = (terrains(&before), terrains(&map));
    let inside = |(x, y): (u32, u32)| x.abs_diff(middle) <= radius && y.abs_diff(middle) <= radius;
    for (tile, terrain_now) in &new {
        let expected = if inside(*tile) { terrain } else { old[tile] };
        assert_eq!(*terrain_now, expected, "tile {tile:?}");
    }
}

/// A stroke steps a tile at a time from where it was to where the mouse is, the end included
/// and the start not, along the straight line.
#[test]
fn a_stroke_steps_along_the_line() {
    assert_eq!(Editing::line((2, 2), (2, 2)), vec![], "no move, no step");
    let slope = vec![(4, 2), (3, 1), (2, 1), (1, 0), (0, 0), (0, 0)];
    assert_eq!(Editing::line((0, 0), (4, 2)), slope, "a point a tile's length along");
}

/// With the user's data, the players tab's edits on Waterloo's first player (its starting
/// epoch one later, a hundred more of every stockpile it shows, its stance toward the second
/// player turned, and a new name) read back from the saved file, and the second player is as
/// it was.
#[test]
fn the_players_tab_edits_read_back() {
    let Some((mut editing, copy)) = waterloo("players") else { return };
    let rows = editing.player_rows();
    let (first, second) = (rows[0].clone(), rows[1].clone());
    use super::boxes::PanelBox;
    let later = first.epoch.map_or(0, |e| e + 1);
    let start = (first.index, PanelBox::StartEpoch(1));
    let advanced = editing.choose_player_line(start, later, &[]);
    for slot in 2..=6 {
        let more = first.stockpile[slot as usize] + 100;
        assert!(editing.set_stockpile(first.index, slot, more), "slot {slot}");
        assert!(!editing.set_stockpile(first.index, slot, more), "the same amount again");
    }
    assert!(editing.toggle_stance(first.index, second.index), "a stance turned");
    assert!(!editing.toggle_stance(first.index, first.index), "never toward itself");
    assert!(editing.rename(first.index, "Wellington"), "renamed");
    let (_, players, _) = saved_chunks(&editing, &copy);
    let mut read = Vec::new();
    scenario::players::read(
        &players,
        &mut |p| read.push((p.index, p.name.to_vec(), p.epoch, p.stockpile, p.diplomacy)),
        &mut |_| {},
    )
    .unwrap();
    let now = read.iter().find(|p| p.0 == first.index).unwrap();
    assert_eq!(&now.1[..], b"Wellington", "the new name");
    let epoch = first.epoch.map(|e| if advanced { e + 1 } else { e });
    assert_eq!(now.2, epoch, "the starting epoch");
    for slot in 2..=6 {
        assert_eq!(now.3[slot], first.stockpile[slot] + 100, "slot {slot}");
    }
    let shown = first.diplomacy[second.index as usize].max(second.diplomacy[first.index as usize]);
    let turned = u32::from(shown == 0);
    assert_eq!(now.4[second.index as usize], turned, "the stance turned");
    let other = read.iter().find(|p| p.0 == second.index).unwrap();
    assert_eq!(other.3, second.stockpile, "the other player is as it was");
}

/// With the user's data, CPU Only turned for the first player is the third flag of the first
/// block of the saved header's options, and nothing else of the header changes; Set All Players
/// on the second page leaves it, row 0 having no such box (0056ab3f, 0056a144).
#[test]
fn computer_only_is_saved_in_the_header() {
    let Some((mut editing, copy)) = waterloo("computer-only") else { return };
    std::fs::remove_file(&copy).unwrap();
    let flags = |editing: &Editing| {
        let file = super::packed_file(editing).unwrap();
        let parsed = scenario::Scenario::parse(&file).unwrap();
        let header = scenario::header::read(parsed.header_bytes).unwrap();
        (
            header.options.players.map(|p| p.flags[2] != 0),
            header.options.words,
            parsed.header_bytes.len(),
        )
    };
    let before = flags(&editing);
    let rows = editing.player_rows();
    assert_eq!(rows[0].computer_only, before.0[0], "the first player's block");
    assert!(editing.toggle_computer_only(rows[0].index), "turned");
    let mut expected = before;
    expected.0[0] = !expected.0[0];
    assert_eq!(flags(&editing), expected, "one flag of the header");
    let template = super::player_pages::template();
    editing.set_all_players((super::player_pages::Page::Civilization, &template), &[]);
    assert_eq!(flags(&editing), expected, "row 0 has no such box");
}

/// With the user's data, the colour button gives the first player the next of the game's
/// colours, the first after the sixteenth: the options keep its place and the player its parts
/// (0063e1e6, 0056ab3f). Typing into a resource's box writes each change, six digits at most.
#[test]
fn the_colour_button_and_the_resource_boxes_write_the_player() {
    use platform::Event;
    let Some((mut editing, copy)) = waterloo("colour") else { return };
    std::fs::remove_file(&copy).unwrap();
    let Ok(colors) = crate::skirmish::colour_table(&root()) else { return };
    let words = super::Words::load(&root(), editing.world.colours.len());
    let player = editing.player_rows()[0].index;
    let start = editing.player_rows()[0].color_index;
    for step in 1..=17 {
        assert!(editing.next_color(player, &colors), "press {step}");
        let row = editing.player_rows().remove(0);
        assert_eq!(row.color_index, (start + step) % 16, "press {step}");
        let mut found = None;
        scenario::players::read(
            &editing.players,
            &mut |p| {
                if p.index == player {
                    found = Some(p.color);
                }
            },
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(found, Some(colors[row.color_index as usize]), "its parts");
    }
    let mut brush = super::Brush::new(&editing, &words);
    use super::player_pages::{RowPress, TypedBox, press, type_row};
    let food = RowPress::Type(TypedBox::Amount(2));
    press((player, food), &mut editing, &mut brush, &words);
    let held = editing.player_rows()[0].stockpile[2].to_string();
    let typed = brush.typed.as_mut().expect("typed into");
    assert_eq!(typed.2, held, "typing goes on from the amount");
    typed.2.clear();
    for c in "12x345678".chars() {
        assert!(type_row(&Event::Text(c), &mut editing, &mut brush));
    }
    assert_eq!(editing.player_rows()[0].stockpile[2], 123_456, "six digits");
    let back = Event::KeyDown(platform::KEY_BACKSPACE);
    assert!(type_row(&back, &mut editing, &mut brush));
    assert_eq!(editing.player_rows()[0].stockpile[2], 12_345, "one taken back");
    let done = Event::KeyDown(platform::KEY_RETURN);
    assert!(type_row(&done, &mut editing, &mut brush));
    assert!(brush.typed.is_none(), "Return ends it");
    assert!(!type_row(&done, &mut editing, &mut brush), "no box");
    press((player, RowPress::Type(TypedBox::Name)), &mut editing, &mut brush, &words);
    assert!(type_row(&Event::Text('1'), &mut editing, &mut brush));
    assert!(editing.player_rows()[0].name.ends_with('1'), "a name takes any character");
    press((0, food), &mut editing, &mut brush, &words);
    let before = editing.player_rows();
    assert!(type_row(&Event::Text('5'), &mut editing, &mut brush));
    assert_eq!(brush.template.stockpile[2], 10_005, "row 0 keeps its own");
    assert_eq!(editing.player_rows(), before, "and no player's");
}

/// The epoch boxes list the game's fourteen, the end's from the start on, and a civilization the
/// list lacks chooses its first line (0056a60b); a line chosen sets the end counted from the start
/// (0056a5b1), and a start after the end takes it along.
#[test]
fn the_players_lists_count_the_end_from_the_start() {
    use super::boxes::PanelBox;
    let lists = super::player_pages::Lists::new(&|_| None, &[]);
    let Some((mut editing, copy)) = waterloo("player-lists") else { return };
    std::fs::remove_file(&copy).unwrap();
    let mut row = editing.player_rows().remove(0);
    (row.epoch, row.end_epoch) = (Some(3), Some(5));
    let (lines, at) = lists.lines(PanelBox::EndEpoch(1), &row);
    assert_eq!((lines.len(), at), (11, 2), "from the fourth on");
    assert_eq!(lists.lines(PanelBox::StartEpoch(1), &row).1, 3);
    row.civilization = "Atlantis".to_owned();
    assert_eq!(lists.lines(PanelBox::Civilization(1), &row).1, 0, "not listed");
    let player = row.index;
    let mut choose = |which, line| {
        let _ = editing.choose_player_line((player, which), line, &[]);
        let now = editing.player_rows().remove(0);
        (now.epoch.unwrap(), now.end_epoch.unwrap())
    };
    choose(PanelBox::StartEpoch(1), 2);
    assert_eq!(choose(PanelBox::EndEpoch(1), 4), (2, 6), "four after the start");
    assert_eq!(choose(PanelBox::StartEpoch(1), 4), (4, 6), "the end stays");
    assert_eq!(choose(PanelBox::StartEpoch(1), 9), (9, 9), "the end goes along");
    assert_eq!(choose(PanelBox::EndEpoch(1), 5), (9, 9), "no fifteenth epoch");
}

/// With the user's data, Set All Players copies row 0, "All Players", to every player (00566571,
/// 0056a144): the first page its resources and epochs, the computer page its boxes to the
/// computer players; never a name or a colour, and nothing of a page not shown.
#[test]
fn set_all_players_copies_the_page_shown() {
    use super::player_pages::{Page, template};
    let Some((mut editing, copy)) = waterloo("set-all") else { return };
    let before = editing.player_rows();
    let mut all = template();
    all.stockpile[2] = 700;
    assert!(editing.set_all_players((Page::Resources, &all), &[]), "copied");
    let (_, players, _) = saved_chunks(&editing, &copy);
    editing.players = players;
    let after = editing.player_rows();
    assert_eq!(after.len(), before.len(), "the same players");
    for (row, was) in after.iter().zip(&before) {
        assert_eq!((&row.name, row.color), (&was.name, was.color), "each its own");
        assert_eq!(row.stockpile[2..], [700, 1000, 1000, 1000, 1000], "the resources");
        assert!(was.epoch.is_none() || row.epoch == Some(0), "the start epoch");
        assert_eq!((row.diplomacy, row.ai), (was.diplomacy, was.ai), "nothing of another page");
        assert_eq!(row.civilization, was.civilization, "nor of the second");
    }
    all.ai = Some(([true, false, true, false, true, false, true, false], 35));
    editing.set_all_players((Page::Computer, &all), &[]);
    for (row, was) in editing.player_rows().iter().zip(&after) {
        assert_eq!(row.ai, if was.computer { all.ai } else { None }, "the computers' boxes");
    }
}

/// With the user's data, Waterloo's Max Players box opens on the thirteen players in use, offers
/// as many as the file holds, and choosing its first line leaves two (0056399f).
#[test]
fn max_players_is_chosen_from_the_players_loaded() {
    let Some((mut editing, copy)) = waterloo("max-players") else { return };
    std::fs::remove_file(&copy).unwrap();
    let players = u32::try_from(editing.player_rows().len()).unwrap();
    let (now, most) = editing.max_players();
    assert!(players > 8, "more than eight");
    assert_eq!(now, players, "the players in use");
    assert!(most >= players, "the players the file holds");
    assert!(!editing.choose_max_players(players - 2), "as it is");
    assert!(!editing.choose_max_players(most - 1), "past the last");
    assert!(editing.choose_max_players(0), "two");
    assert_eq!((editing.player_rows().len(), editing.max_players()), (2, (2, most)));
}

/// With the user's data, a complex unit of Waterloo turned to facing 3 (−90 degrees) reads back
/// from the saved file with that turn and its place kept; a plain unit does not turn.
#[test]
fn the_rotation_turns_a_unit() {
    let Some((mut editing, copy)) = waterloo("rotate") else { return };
    let mut complex = std::collections::BTreeMap::new();
    scenario::players::read(&editing.players, &mut |_| {}, &mut |u| {
        complex.insert(u.unit_id, u.transform);
    })
    .unwrap();
    let at = editing.ids.iter().position(|id| complex[id].is_some()).unwrap();
    let id = editing.ids[at];
    let before = complex[&id].unwrap();
    assert!(editing.rotate(at, 3), "a complex unit turns");
    if let Some(plain) = editing.ids.iter().position(|id| complex[id].is_none()) {
        assert!(!editing.rotate(plain, 3), "a plain unit has no facing");
    }
    let (_, players, _) = saved_chunks(&editing, &copy);
    let mut after = None;
    scenario::players::read(&players, &mut |_| {}, &mut |u| {
        if u.unit_id == id {
            after = u.transform;
        }
    })
    .unwrap();
    let after = after.unwrap();
    assert_eq!(&after[..3], &[0.0, 1.0, 0.0], "cos 0, −sin 1");
    assert_eq!(&after[4..7], &[-1.0, 0.0, 0.0], "sin −1, cos 0");
    assert_eq!(
        (after[3], after[7], after[11]),
        (before[3], before[7], before[11]),
        "kept in place"
    );
}

/// With the user's data, Create Map replaces Waterloo with a 40 by 56 map of terrain 2 and no
/// units, which the saved file reads back with its players as they were and no triggers; undo brings Waterloo's
/// map back.
#[test]
fn create_map_writes_a_new_blank_map() {
    let Some((mut editing, copy)) = waterloo("new") else { return };
    let waterloo_map = editing.world.map_chunk().to_vec();
    let rows = editing.player_rows();
    editing.checkpoint();
    editing.new_map((40, 56), 2).unwrap();
    assert!(editing.ids.is_empty() && editing.placed.is_empty(), "no units");
    assert_eq!(editing.world.map().unwrap().side(), 96, "the sides' sum");
    let (map, players, bytes) = saved_chunks(&editing, &copy);
    let parsed = scenario::map::Map::parse(&map).unwrap();
    assert_eq!((parsed.side_a, parsed.side_b, parsed.default_terrain), (40, 56, 2));
    assert!(terrains(&map).values().all(|t| *t == 2), "every tile terrain 2");
    let mut units = 0;
    scenario::players::read(&players, &mut |_| {}, &mut |_| units += 1).unwrap();
    assert_eq!(units, 0, "a blank map has no units");
    assert!(!rows.is_empty() && editing.player_rows() == rows, "the players stay");
    let (triggers, _) = super::trigger_chunk(&bytes);
    assert_eq!(triggers, Some(super::triggers::empty_chunk()), "a new scenario manager");
    assert!(editing.step_back(), "the new map is an edit");
    assert_eq!(editing.world.map_chunk(), &waterloo_map[..], "undo brings the old map back");
}

/// Every tab lays out its row of tabs with itself chosen, and pressing a tab's button, or a
/// brush's, on the design gives its action; a point on the map presses nothing.
#[test]
fn the_panel_lays_out_every_tab() {
    let captions = panel::TABS.map(|(_, _, plain)| plain.to_owned());
    let row = super::tools::PlayerRow {
        index: 1,
        name: "One".to_owned(),
        epoch: Some(3),
        end_epoch: Some(5),
        stockpile: [0; 7],
        diplomacy: [0; 17],
        computer: false,
        civilization: String::new(),
        shared_sight: true,
        computer_only: false,
        color: 0x00ff_0000,
        color_index: 1,
        ai: None,
    };
    let players =
        [row.clone(), super::tools::PlayerRow { index: 2, name: "Two".to_owned(), ..row }];
    let names = ["One".to_owned(), "Two".to_owned()];
    let map_choice = super::map_page::Choice::default();
    let map_words = super::map_page::Words::new(
        &|_| None,
        vec![(0, "Grass".to_owned())],
        (Vec::new(), Vec::new()),
    );
    let unit_captions = super::units_page::captions(&|_| None);
    let player_lists = super::player_pages::Lists::new(&|_| None, &[]);
    let shown = panel::Shown {
        captions: &captions,
        brush: 1,
        colour_rows: &super::terrain_list::Rows {
            lines: vec![(3, "Dirt".to_owned()), (6, "Sand".to_owned())],
            scrolls: false,
        },
        colour_at: Some(6),
        terrain_captions: &["Terrain", "Bulldozer", "Type", "Color"].map(str::to_owned),
        level: 4,
        elevation: scenario::elevation::Mode::Land,
        map: (&map_choice, &map_words),
        open: None,
        hide_ui: ("Hide UI", false),
        units: super::units_page::Page {
            captions: &unit_captions,
            filter: 0,
            owner: 1,
            sort: 0,
            players: &names,
            player: 0,
            open: None,
            rows: &[(0, "Tree".to_owned()), (1, "Rock".to_owned())],
            at: 1,
            unit: None,
            armed: "",
            facing: 1,
            cargo: None,
        },
        bulldozer: false,
        players: &players,
        tech_choice: super::techs_page::Choice::default(),
        techs: &super::techs_page::Techs::default(),
        techs_off: None,
        player: 1,
        player_page: super::player_pages::Page::default(),
        typed: &None,
        template: &super::player_pages::template(),
        player_lists: &player_lists,
        triggers: &[],
        story: &[],
        diplomacy: &[],
        terrain_rows: &super::terrain_list::Rows {
            lines: vec![(0, "Grass".to_owned()), (1, "Desert".to_owned())],
            scrolls: true,
        },
        terrain_at: 0,
        max_players: (2, 2),
        raise_lower: &["Raise/Lower".to_owned(), "Terrain".to_owned()],
    };
    for (tab, _, _) in panel::TABS {
        let controls = panel::controls(tab, &shown);
        let chosen = controls.iter().find(|c| c.on && matches!(c.action, Some(Action::Tab(_))));
        assert_eq!(chosen.and_then(|c| c.action), Some(Action::Tab(tab)), "{tab:?} chosen");
        let centre =
            |r: &view::layout::Rectangle| ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
        for control in controls.iter().filter(|c| c.action.is_some()) {
            // A slider answers with the value under the press: its middle, at its centre.
            let expected = control
                .slider
                .map_or(control.action, |s| Some(Action::LevelAt((s.low + s.high) / 2)));
            assert_eq!(panel::hit(&controls, centre(&control.rect)), expected, "{}", control.text);
        }
        assert_eq!(panel::hit(&controls, (400.0, 300.0)), None, "{tab:?}: nothing pressed there");
    }
    let units = panel::controls(Tab::Units, &shown);
    let rows: Vec<_> =
        units.iter().filter(|c| matches!(c.action, Some(Action::UnitPick(_)))).collect();
    assert_eq!(rows.len(), 2, "a row for each line in view");
    assert_eq!(rows.iter().filter(|c| c.on).count(), 1, "the chosen line marked");
    assert!(rows[1].on && rows[1].action == Some(Action::UnitPick(1)), "the line chosen");
    let terrain = panel::controls(Tab::Terrain, &shown);
    let brushes = terrain.iter().filter(|c| matches!(c.action, Some(Action::Brush(_))));
    assert_eq!(brushes.clone().count(), 5, "five brush sizes");
    assert_eq!(brushes.filter(|c| c.on).count(), 1, "one chosen");
}

/// The scenario chunk of the saved file `bytes`, unpacked.
fn saved_triggers(bytes: &[u8]) -> Vec<u8> {
    super::chunk_body(bytes, scenario::ChunkKind::Scenario).unwrap()
}

/// With the user's data, Waterloo opened and saved with no edits keeps its scenario chunk byte
/// for byte; then a new trigger made on the triggers tab, renamed by typing, given a new
/// condition (a diplomacy test) and an existing effect, moved up one place, and a condition
/// deleted, read back from the saved file: the trigger with its name, id and references, the
/// counters raised, the deleted condition's references remapped, the rest of the chunk as it
/// was.
#[test]
fn the_triggers_tab_edits_read_back() {
    use super::trigger_form::{Field, Press, Text};
    use super::triggers::{Change, Pool, Statement};
    let Some((editing, copy)) = waterloo("triggers") else { return };
    let original = editing.triggers.clone().unwrap();
    let (_, _, bytes) = saved_chunks(&editing, &copy);
    assert!(saved_triggers(&bytes) == original, "an unedited chunk is saved as it was");
    let Some((mut editing, copy)) = waterloo("triggers") else { return };
    let mut choice = super::trigger_form::Choice::default();
    let before = super::triggers::Lists::read(&original).unwrap();
    let triggers = before.count(Pool::Trigger);
    assert!(
        editing.press_trigger(Press::New, &mut choice, &TechLists::default()),
        "a trigger made"
    );
    assert_eq!(choice.picked[0], triggers, "the new trigger picked");
    editing.press_trigger(Press::Type(Text::Name), &mut choice, &TechLists::default());
    choice.typing.as_mut().unwrap().1 = "Hold the farm".to_owned();
    assert!(editing.type_trigger_text(&mut choice), "renamed");
    // A new trigger holds one reference of each kind, to the built-ins (`005b90b2`).
    assert!(editing.press_trigger(
        Press::Reference(Statement::Then, 0, Change::Set(3)),
        &mut choice,
        &TechLists::default()
    ));
    editing.press_trigger(Press::Type(Text::Delay(0)), &mut choice, &TechLists::default());
    choice.typing.as_mut().unwrap().1 = "5".to_owned();
    assert!(editing.type_trigger_text(&mut choice), "a delay typed");
    editing.press_trigger(Press::Page(Pool::Condition), &mut choice, &TechLists::default());
    assert!(
        editing.press_trigger(Press::New, &mut choice, &TechLists::default()),
        "a condition made"
    );
    // It goes before the Exists conditions (`CreateCondition` 005a05c9).
    let exists = before.conditions.iter().position(|c| c.kind == 1);
    let condition =
        exists.map_or(before.count(Pool::Condition), |at| u32::try_from(at).unwrap()) + 1;
    for _ in 0..3 {
        assert!(editing.press_trigger(
            Press::Field(Field::ConditionKind, 1),
            &mut choice,
            &TechLists::default()
        ));
    }
    editing.press_trigger(Press::Page(Pool::Trigger), &mut choice, &TechLists::default());
    let change = Change::Set(condition);
    assert!(editing.press_trigger(
        Press::Reference(Statement::If, 0, change),
        &mut choice,
        &TechLists::default()
    ));
    assert!(
        editing.press_trigger(Press::Priority(-1), &mut choice, &TechLists::default()),
        "moved up"
    );
    // The first condition, which campaign triggers refer to, is deleted.
    editing.press_trigger(Press::Page(Pool::Condition), &mut choice, &TechLists::default());
    editing.press_trigger(Press::Pick(0), &mut choice, &TechLists::default());
    assert!(
        editing.press_trigger(Press::Delete, &mut choice, &TechLists::default()),
        "a condition deleted"
    );
    let (_, _, bytes) = saved_chunks(&editing, &copy);
    let body = saved_triggers(&bytes);
    let after = super::triggers::Lists::read(&body).unwrap();
    assert_eq!(after.count(Pool::Trigger), triggers + 1, "one trigger more");
    let conditions = before.count(Pool::Condition);
    assert_eq!(after.count(Pool::Condition), conditions, "one made, one deleted");
    let moved = (triggers - 1) as usize;
    let made = &after.triggers[moved];
    assert_eq!(made.name, b"Hold the farm", "the name typed");
    assert_eq!(made.id, before.summary.ids_last[0] + 1, "the next id");
    assert_eq!(after.summary.ids_last[0], made.id, "the counter raised");
    let ifs: Vec<_> = made.conditions.clone().collect();
    // With the first condition deleted, the new one is one place lower.
    assert_eq!(ifs.len(), 1, "one condition");
    assert_eq!(ifs[0].condition, condition - 1, "remapped down one");
    let new_condition = &after.conditions[(condition - 2) as usize];
    assert_eq!(new_condition.kind, 5, "stepped from 2 to a diplomacy test");
    let thens: Vec<_> = made.effects.clone().collect();
    assert_eq!((thens[0].effect, thens[0].delay_seconds), (3, 5), "the effect and its delay");
    let first_before = before.ifs.iter().flatten().filter(|r| r.condition == 1).count();
    let none_after = after.ifs.iter().flatten().filter(|r| r.condition == 0).count();
    let none_before = before.ifs.iter().flatten().filter(|r| r.condition == 0).count();
    assert_eq!(none_after, none_before + first_before, "the deleted one's references to none");
    assert_eq!(after.triggers[moved + 1].name, before.triggers[moved].name, "swapped down");
    assert_eq!(after.effects, before.effects, "the effects as they were");
}

/// With the user's data, the story tab's instructions set to a new text read back from the
/// saved file's header and its scenario chunk, the other texts as they were; undo brings the
/// old text back.
#[test]
fn the_story_tab_edits_read_back() {
    let Some((mut editing, copy)) = waterloo("story") else { return };
    let old = editing.story(5);
    let hints = editing.story(1);
    assert!(editing.set_story(5, "Hold Hougoumont until the Prussians arrive."));
    assert_eq!(editing.story(5), "Hold Hougoumont until the Prussians arrive.");
    let (_, _, bytes) = saved_chunks(&editing, &copy);
    let parsed = scenario::Scenario::parse(&bytes).unwrap();
    assert_eq!(parsed.header.texts[5], b"Hold Hougoumont until the Prussians arrive.");
    assert_eq!(super::triggers::latin(parsed.header.texts[1]), hints, "the hints kept");
    let body = saved_triggers(&bytes);
    let lists = super::triggers::Lists::read(&body).unwrap();
    assert_eq!(lists.summary.texts[5], b"Hold Hougoumont until the Prussians arrive.");
    assert!(editing.step_back(), "the edit undone");
    assert_eq!(editing.story(5), old, "the old text back");
}

/// With the user's data, the players tab's civilization combo box gives a player a premade
/// civilization: its name and powers read back from the saved file with the points earned, the
/// points available spent, and the other player as it was; stepping back gives none.
#[test]
fn a_civilization_chosen_is_saved_with_its_powers() {
    let Some((mut editing, copy)) = waterloo("civilization") else { return };
    let choices = super::civilizations::load(&root(), "nobody");
    let Some(first) = choices.first() else { return };
    let rows = editing.player_rows();
    let (person, other) = (rows[0].index, rows[1].clone());
    assert!(editing.choose_civilization(person, 1, &choices), "the first premade civilization");
    assert!(!editing.choose_civilization(person, 1, &choices), "the same again");
    assert!(!editing.choose_civilization(person, choices.len() + 1, &choices), "no such line");
    let (_, players, _) = saved_chunks(&editing, &copy);
    let mut read = Vec::new();
    scenario::players::read(
        &players,
        &mut |p| read.push((p.index, p.civilization.to_vec(), p.power_codes().collect::<Vec<_>>())),
        &mut |_| {},
    )
    .unwrap();
    let now = read.iter().find(|p| p.0 == person).unwrap();
    assert_eq!(now.1, first.name.as_bytes(), "the name");
    assert_eq!(now.2, first.codes, "the powers");
    assert!(!first.codes.is_empty(), "a premade civilization has powers");
    assert_eq!(first.words.0, 0, "the points available spent");
    assert!(first.words.1 > 0, "the points earned");
    let kept = read.iter().find(|p| p.0 == other.index).unwrap();
    assert_eq!(kept.1, other.civilization.as_bytes(), "the other player is as it was");
}

/// With the user's data, the triggers tab on Waterloo's first trigger, its first condition and
/// its first effect is drawn headless into game/compare/port-editor-triggers*.bmp, with every
/// control inside the design; the trigger page shows the statement's If and Then.
#[test]
fn the_triggers_tab_is_captured() {
    let Some((editing, copy)) = waterloo("capture") else { return };
    std::fs::remove_file(&copy).unwrap();
    let words = super::Words::load(&root(), editing.world.colours.len());
    let look = panel::Look::load(&root());
    let mut brush = super::Brush::new(&editing, &words);
    brush.tab = Tab::Triggers;
    let size = (800u32, 600u32);
    let target = root().join("game/compare");
    std::fs::create_dir_all(&target).unwrap();
    for (page, name) in [(0usize, "trigger"), (1, "condition"), (2, "effect")] {
        brush.trigger.page = page;
        let controls = editing.controls(&brush, &words);
        assert!(controls.iter().all(|c| c.rect.right <= 800.0 && c.rect.bottom <= 600.0));
        if page == 0 {
            assert!(controls.iter().any(|c| c.text == "If"), "the statement");
            assert!(controls.iter().any(|c| c.text == "Then"), "its effects");
        }
        let mut pixels = vec![0u32; (size.0 * size.1) as usize];
        panel::draw(&look, brush.tab, &controls, size, &mut pixels);
        write_picture(&format!("port-editor-triggers-{name}.bmp"), size, &pixels);
    }
}

/// With the user's data, the panel's own tabs are drawn headless into
/// game/compare/port-editor-*.bmp, and the terrain tab keeps the rectangles of `EEUIFSETerrain`
/// 0059b710: five lines 16 high in each list, the Bulldozer disabling them but not hiding them.
#[test]
fn the_panel_tabs_are_captured() {
    let Some((editing, copy)) = waterloo("panel-capture") else { return };
    std::fs::remove_file(&copy).unwrap();
    let words = super::Words::load(&root(), editing.world.colours.len());
    let look = panel::Look::load(&root());
    let mut brush = super::Brush::new(&editing, &words);
    assert_eq!(brush.terrain, words.sorted[0], "the list's first line");
    let target = root().join("game/compare");
    std::fs::create_dir_all(&target).unwrap();
    let capture = |controls: &[panel::Control], tab: Tab, name: &str| {
        let mut pixels = vec![0u32; 800 * 600];
        panel::draw(&look, tab, controls, (800, 600), &mut pixels);
        write_picture(&format!("port-editor-{name}.bmp"), (800, 600), &pixels);
    };
    for (tab, name) in [
        (Tab::Map, "map"),
        (Tab::Elevation, "elevation"),
        (Tab::Terrain, "terrain"),
        (Tab::Units, "units"),
    ] {
        brush.tab = tab;
        capture(&editing.controls(&brush, &words), tab, name);
    }
    use super::player_pages::Page;
    brush.tab = Tab::Players;
    for (page, name) in [
        (Page::Resources, "players-1"),
        (Page::Civilization, "players-2"),
        (Page::Computer, "players-3"),
        (Page::Techs, "players-4"),
        (Page::Diplomacy, "players-5"),
    ] {
        brush.player_page = page;
        capture(&editing.controls(&brush, &words), Tab::Players, name);
    }
    brush.tab = Tab::Terrain;
    let lines = |brush: &super::Brush| -> Vec<panel::Control> {
        let all = editing.controls(brush, &words);
        let swatch = |c: &panel::Control| matches!(c.swatch, Some(panel::Swatch::Terrain(_)));
        all.into_iter().filter(swatch).collect()
    };
    let shown = lines(&brush);
    assert_eq!(shown.len(), 5, "five terrains");
    assert!(shown.iter().all(|c| c.rect.left == 252.0 && c.rect.bottom - c.rect.top == 16.0));
    assert!(shown[0].on && shown.iter().all(|c| c.action.is_some()), "the first chosen");
    brush.bulldozer = true;
    let shown = lines(&brush);
    assert!(shown.len() == 5 && shown.iter().all(|c| c.action.is_none()), "disabled, not gone");
}

/// With the user's data, the trigger screen keeps the rectangles the constructor gives it
/// (`EESETriggerScreen::EESETriggerScreen` 0056b75e): the five page buttons at y 290 to 309 over
/// x 4 to 303, the list of records at (4, 312) to (303, 416), New, Duplicate and Delete at y 418
/// to 437, and every field of every page below them, on the design.
#[test]
fn the_trigger_screen_keeps_the_originals_rectangles() {
    use super::trigger_form::Press;
    let Some((editing, copy)) = waterloo("trigger-screen") else { return };
    std::fs::remove_file(&copy).unwrap();
    let words = super::Words::load(&root(), editing.world.colours.len());
    let mut brush = super::Brush::new(&editing, &words);
    brush.tab = Tab::Triggers;
    for page in 0..5 {
        brush.trigger.page = page;
        let controls = editing.controls(&brush, &words);
        let of = |wanted: fn(&Press) -> bool| -> Vec<_> {
            controls
                .iter()
                .filter(|c| matches!(c.action, Some(Action::Trigger(p)) if wanted(&p)))
                .collect()
        };
        let pages = of(|p| matches!(p, Press::Page(_)));
        assert_eq!(pages.len(), 5, "five page buttons");
        assert!(pages.iter().all(|c| c.rect.top == 290.0 && c.rect.bottom == 309.0));
        assert!((pages[0].rect.left, pages[4].rect.right) == (4.0, 303.0), "across 4 to 303");
        let rows = of(|p| matches!(p, Press::Pick(_)));
        // The list box is 4 to 303; its scroll bar takes the last 18.
        assert!(rows.iter().all(|c| c.rect.left == 4.0 && [285.0, 303.0].contains(&c.rect.right)));
        assert!(rows.iter().all(|c| c.rect.top >= 312.0 && c.rect.bottom <= 416.0));
        let made = of(|p| matches!(p, Press::New | Press::Duplicate | Press::Delete));
        assert_eq!(made.len(), 3, "New, Duplicate and Delete");
        assert!(made.iter().all(|c| c.rect.top == 418.0 && c.rect.bottom == 437.0));
        let fields = of(|p| matches!(p, Press::Field(..) | Press::Type(_) | Press::Open(_)));
        // The object and area pages' own controls (0057ed81, 0056d39a) start higher, at the
        // owner combo box, the name's box and the radio buttons or the kind combo box, from y 290.
        // The trigger, condition and effect pages' too (00583705, 0056ea99, 00572a2a).
        let top: f32 = if page == 1 || page == 2 { 359.0 } else { 290.0 };
        assert!(fields.iter().all(|c| c.rect.top >= top.min(290.0) && c.rect.bottom <= 600.0));
        if page == 1 || page == 2 {
            assert!(fields.iter().any(|c| c.rect.top == top), "the type's combo box");
        }
        assert!(controls.iter().all(|c| c.rect.right <= 800.0 && c.rect.bottom <= 600.0));
    }
}

/// With the user's data, the combo lists made once have the lines the original's loops make:
/// the object page's unit types open with Any and ascend by class, the AI variables are the
/// attributes `dbcpbehavior` marks for the editor, and the calamity and graphic lists name
/// every line.
#[test]
fn the_combo_lists_are_made_from_the_databases() {
    let Some((editing, copy)) = waterloo("combo-lists") else { return };
    std::fs::remove_file(&copy).unwrap();
    let words = super::Words::load(&root(), editing.world.colours.len());
    let lists = &words.techs;
    assert_eq!(lists.classes[0].id, 0, "Any first");
    assert!(lists.classes.len() > 100, "the editor-listed classes");
    assert!(lists.classes.windows(2).all(|w| w[0].id < w[1].id), "in class order");
    assert!(!lists.variables.is_empty() && lists.variables.len() < 0x81, "some attributes");
    assert!(lists.variables.iter().all(|l| l.id > 0 && l.id <= 0x80), "attributes 1 to 128");
    assert!(!lists.calamities.is_empty() && !lists.graphics.is_empty());
    assert!(lists.graphics.iter().all(|l| l.id >= 1), "an id of 1 or more");
}

/// The units on the saved file's players chunk, by id, with their tiles.
fn saved_units(players: &[u8]) -> std::collections::BTreeMap<u32, (i32, i32)> {
    let mut units = std::collections::BTreeMap::new();
    scenario::players::read(players, &mut |_| {}, &mut |u| {
        units.insert(u.unit_id, (u.tile_x, u.tile_y));
    })
    .unwrap();
    units
}

/// With the user's data, the Bulldozer (`EESEAPaintMoutains`) on the Tiny brush around a unit's
/// tile deletes every unit standing on the 5 by 5 square, which the saved file reads back
/// without them, and keeps every unit off it.
#[test]
fn the_bulldozer_clears_the_brushed_square() {
    let Some((mut editing, copy)) = waterloo("bulldozer") else { return };
    let before = saved_units(&editing.players);
    let first = editing.placed[0];
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a tile")]
    let tile = (first.x as u32, first.y as u32);
    assert!(editing.bulldoze(tile, 2), "a unit stood there");
    let (_, players, _) = saved_chunks(&editing, &copy);
    let after = saved_units(&players);
    #[allow(clippy::cast_possible_wrap, reason = "a tile")]
    let inside = |(x, y): (i32, i32)| {
        (tile.0 as i32 - 2..=tile.0 as i32 + 2).contains(&x)
            && (tile.1 as i32 - 2..=tile.1 as i32 + 2).contains(&y)
    };
    assert!(after.values().all(|t| !inside(*t)), "nothing left on the square");
    let kept = before.iter().filter(|(_, t)| !inside(**t)).count();
    assert!(after.len() <= kept, "only units on the square (and their cargo) went");
    assert!(after.len() < before.len(), "some went");
}

/// With the user's data, Delete takes the first chosen unit only, and with Shift every chosen
/// unit (`EESEUnit::UpdateKeys`, `EESEADeleteUnit::Execute`); a Shift click adds to the
/// selection and a plain click replaces it.
#[test]
fn delete_takes_the_first_chosen_unit_or_all() {
    let Some((mut editing, copy)) = waterloo("delete") else { return };
    let words = super::Words::load(&root(), editing.world.colours.len());
    let mut brush = super::Brush::new(&editing, &words);
    let tile = |at: usize| {
        let p = editing.placed[at];
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a tile")]
        (p.x as u32, p.y as u32)
    };
    let picks: Vec<usize> = (0..editing.ids.len())
        .map(|at| editing.pick(tile(at)).unwrap())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .take(3)
        .collect();
    let chosen: Vec<u32> = picks.iter().map(|at| editing.ids[*at]).collect();
    editing.click_unit(&mut brush, Some(chosen[0]));
    brush.shift = true;
    editing.click_unit(&mut brush, Some(chosen[1]));
    editing.click_unit(&mut brush, Some(chosen[2]));
    assert_eq!(brush.selection.ids(), &chosen[..], "chosen in order");
    brush.shift = false;
    assert!(editing.delete_selection(&mut brush, false), "the first");
    assert_eq!(brush.selection.ids(), &chosen[1..], "the rest stay chosen");
    assert!(editing.delete_selection(&mut brush, true), "the rest");
    assert!(brush.selection.ids().is_empty(), "nothing chosen");
    let (_, players, _) = saved_chunks(&editing, &copy);
    let after = saved_units(&players);
    assert!(chosen.iter().all(|id| !after.contains_key(id)), "all three gone");
}

/// With the user's data, the rotate button turns every chosen complex unit whose class turns
/// (angular acceleration above 0) and leaves the others as they were.
#[test]
fn the_rotation_turns_every_chosen_unit_that_turns() {
    let Some((mut editing, copy)) = waterloo("rotate-all") else { return };
    let words = super::Words::load(&root(), editing.world.colours.len());
    let mut brush = super::Brush::new(&editing, &words);
    let mut classes = std::collections::BTreeMap::new();
    scenario::players::read(&editing.players, &mut |_| {}, &mut |u| {
        classes.insert(u.unit_id, (u.complex, u.class_id, u.transform));
    })
    .unwrap();
    let turning = |id: &u32| {
        let (complex, class, _) = classes[id];
        complex && editing.kinds.get(class as usize).is_some_and(|(turns, _)| *turns)
    };
    let turns = editing.ids.iter().copied().find(|id| turning(id)).unwrap();
    let still = editing.ids.iter().copied().find(|id| classes[id].0 && !turning(id));
    brush.selection.click(super::selection::Click::Select, Some((turns, false)));
    if let Some(still) = still {
        brush.selection.click(super::selection::Click::Toggle, Some((still, false)));
    }
    // From facing 1 (no turn) to 4 (−135 degrees): the period key turns them a step as it goes up,
    // held or not (`EEUIFSEBRotation::UpdateKeyboard` 0058a4f8), and the button the rest.
    let camera = view::scene::Camera::top_down((0.0, 0.0, 0.0), 1.0);
    brush.tab = Tab::Units;
    let period = (0..256).find(|key| platform::scan_code(*key) == Some(0x34)).unwrap();
    for (event, facing) in [
        (platform::Event::KeyDown(period), 1),
        (platform::Event::Text('.'), 1),
        (platform::Event::KeyRepeat(period), 1),
        (platform::Event::KeyUp(period), 2),
    ] {
        super::handle(&event, &mut editing, &mut brush, (&camera, &words, "x.scn"));
        assert_eq!(brush.facing, facing, "{event:?}");
    }
    editing.rotate_selection(&mut brush, 2);
    let (_, players, _) = saved_chunks(&editing, &copy);
    let mut after = std::collections::BTreeMap::new();
    scenario::players::read(&players, &mut |_| {}, &mut |u| {
        after.insert(u.unit_id, u.transform);
    })
    .unwrap();
    let (cos, sin) = scenario::facing::TURNS[4];
    let turned = after[&turns].unwrap();
    assert_eq!((turned[0], turned[4]), (cos, sin), "turned to facing 4");
    if let Some(still) = still {
        assert_eq!(after[&still], classes[&still].2, "a class that does not turn stays");
    }
}

/// The first unit carrying others in the campaigns' scenarios (in file name order), with its
/// occupant count and a copy of its scenario opened for editing; none without the user's files.
fn a_carrier(test: &str) -> Option<(Editing, PathBuf, u32, u32)> {
    let mut files = Vec::new();
    for campaign in std::fs::read_dir(root().join("game/campaigns")).ok()? {
        let Ok(found) = std::fs::read_dir(campaign.ok()?.path().join("scenarios")) else {
            continue;
        };
        files.extend(found.filter_map(|f| Some(f.ok()?.path())));
    }
    files.retain(|f| f.extension().is_some_and(|e| e == "scn"));
    files.sort();
    for file in files {
        let bytes = std::fs::read(&file).ok()?;
        let Ok(players) = super::chunk_body(&bytes, scenario::ChunkKind::Players) else {
            continue;
        };
        let mut holder = None;
        let _ = scenario::players::read(&players, &mut |_| {}, &mut |u| {
            if holder.is_none() && u.complex && u.links.occupant_count > 0 {
                holder = Some((u.unit_id, u.links.occupant_count));
            }
        });
        let Some((id, count)) = holder else { continue };
        let copy = std::env::temp_dir()
            .join(format!("empire-earth-editor-{test}-{}.scn", std::process::id()));
        std::fs::copy(&file, &copy).ok()?;
        let path = copy.to_str()?;
        let world = crate::scene::World::load(&root(), path).ok()?;
        let units = crate::scene::Units::from_path(&root(), path).ok()?;
        let editing = Editing::open(world, &units, (&root(), path)).ok()?;
        return Some((editing, copy, id, count));
    }
    panic!("some campaign unit carries others");
}

/// With the user's data, the first campaign unit that carries others, chosen, lists its
/// occupants in the cargo list by class name (`EESEUnit::UpdateSelection`), and Remove deletes
/// the chosen line's unit (`DeleteSelectedCargoUnit_00589e29`): the saved file no longer holds
/// it, its holder's occupant list is one shorter, and the list loses its line.
#[test]
fn the_cargo_list_names_and_removes_occupants() {
    let Some((mut editing, copy, holder, count)) = a_carrier("cargo") else { return };
    let words = super::Words::load(&root(), editing.world.colours.len());
    let mut brush = super::Brush::new(&editing, &words);
    brush.selection.click(super::selection::Click::Select, Some((holder, true)));
    let name = |class: u32| words.class_name(class);
    let lines = editing.cargo_lines(&brush, &name);
    assert_eq!(lines.len(), count as usize, "every occupant listed");
    assert!(lines.windows(2).all(|w| w[0].name.as_bytes() <= w[1].name.as_bytes()), "sorted");
    brush.cargo_chosen = lines.len() + 3;
    let removed = lines.last().unwrap().id;
    assert!(editing.remove_cargo(&mut brush, &lines), "removed");
    assert_eq!(editing.cargo_lines(&brush, &name).len(), lines.len() - 1, "a line fewer");
    let (_, players, _) = saved_chunks(&editing, &copy);
    let (mut still, mut left) = (false, None);
    scenario::players::read(&players, &mut |_| {}, &mut |u| {
        still |= u.unit_id == removed;
        if u.unit_id == holder {
            left = Some(u.links.occupant_count);
        }
    })
    .unwrap();
    assert!(!still, "the removed unit is gone");
    assert_eq!(left, Some(count - 1), "its holder carries one fewer");
}

/// With the user's data, the object page's Selected Units gives a new object (named in angle
/// brackets) the two units chosen, in the order chosen, and names it after the first's class
/// and number with "+" for the second (`FUN_0058281d`); the saved chunk holds both ids.
#[test]
fn selected_units_become_an_objects_units() {
    use super::trigger_form::Press;
    use super::triggers::Pool;
    let Some((mut editing, copy)) = waterloo("selected-units") else { return };
    let mut choice = super::trigger_form::Choice::default();
    editing.press_trigger(Press::Page(Pool::Object), &mut choice, &TechLists::default());
    assert!(
        editing.press_trigger(Press::New, &mut choice, &TechLists::default()),
        "an object made"
    );
    let ids = [editing.ids[0], editing.ids[1]];
    let classes = editing.unit_classes();
    let name = |id: u32| classes.get(&id).map(|c| format!("class{c}-"));
    let words = super::object_name::Words { none: "None", owners: "Units" };
    assert!(editing.use_selection(&choice, &ids, (&name, words)), "taken");
    let lists = super::triggers::Lists::read(editing.triggers.as_ref().unwrap()).unwrap();
    let at = choice.picked[Pool::Object.slot()] as usize;
    let object = &lists.objects[at];
    assert_eq!(object.unit_ids.clone().collect::<Vec<_>>(), ids, "the chosen units");
    let expected = format!("<{}{}+>", name(ids[0]).unwrap(), ids[0] % 1000);
    assert_eq!(super::triggers::latin(object.name), expected, "named after the first");
    // A line of the Selected Units list names its unit, which the camera centres on.
    assert_eq!(editing.selected_unit_at(&choice, 1, &name), Some(ids[1]), "the second line");
    assert_eq!(editing.selected_unit_at(&choice, 2, &name), None, "no third line");
    assert_eq!(editing.selected_unit_at(&choice, 0, &|_| None), None, "an unnamed unit has none");
    let (_, _, bytes) = saved_chunks(&editing, &copy);
    let saved = saved_triggers(&bytes);
    let lists = super::triggers::Lists::read(&saved).unwrap();
    assert_eq!(lists.objects[at].unit_ids.clone().count(), 2, "saved");
    // A click on the bare ground empties the selection, and the object with it.
    assert!(editing.use_selection(&choice, &[], (&name, words)), "none taken");
    assert_eq!(editing.object_units(&choice), Some((vec![], true)), "none of its units left");
    let lists = super::triggers::Lists::read(editing.triggers.as_ref().unwrap()).unwrap();
    assert_eq!(super::triggers::latin(lists.objects[at].name), "<None>", "named for none");
}

/// With the user's data, an object's default name (`<...>`) follows its record the way
/// `EESETSObject` 0058281d builds it: a new object stepped to a unit type reads `<Archer>`, a
/// Dynamic query adds `*`, a name typed without the opening `<` is left alone, and the object's
/// Exists condition is renamed with it.
#[test]
fn an_objects_default_name_follows_its_record() {
    use super::combos::{TechLine, Which};
    use super::trigger_form::{Field, Press};
    use super::triggers::Pool;
    let Some((mut editing, _copy)) = waterloo("default-name") else { return };
    let classes = vec![
        TechLine { id: 0, name: "<Any>".to_owned() },
        TechLine { id: 5, name: "Archer".to_owned() },
    ];
    let techs = TechLists { classes, ..TechLists::default() };
    assert_eq!(techs.lines(Which::Class).len(), 2, "two unit types");
    let mut choice = super::trigger_form::Choice::default();
    editing.press_trigger(Press::Page(Pool::Object), &mut choice, &techs);
    assert!(editing.press_trigger(Press::New, &mut choice, &techs), "an object made");
    let words = super::object_name::Words { none: "None", owners: "Units" };
    let nobody = |_: u32| None;
    let name_of = |editing: &Editing, choice: &super::trigger_form::Choice| {
        let lists = super::triggers::Lists::read(editing.triggers.as_ref().unwrap()).unwrap();
        let at = choice.picked[Pool::Object.slot()] as usize;
        super::triggers::latin(lists.objects[at].name)
    };
    // A new object is the units chosen, none yet: its default name is string 0x32c9 in brackets.
    assert!(editing.press_trigger(Press::Field(Field::Frozen, 1), &mut choice, &techs));
    assert!(editing.rename_default_object(&choice, (&techs, &nobody, words)), "renamed");
    assert_eq!(name_of(&editing, &choice), "<Player 1 Units*>", "unchecked: the owner's");
    assert!(editing.press_trigger(Press::Field(Field::UnitType, 1), &mut choice, &techs));
    assert!(editing.rename_default_object(&choice, (&techs, &nobody, words)), "renamed");
    assert_eq!(name_of(&editing, &choice), "<Archer*>", "a new object is dynamic");
    assert!(editing.press_trigger(Press::Field(Field::Dynamic, 1), &mut choice, &techs));
    assert!(editing.rename_default_object(&choice, (&techs, &nobody, words)), "renamed");
    assert_eq!(name_of(&editing, &choice), "<Archer>");
    assert!(!editing.rename_default_object(&choice, (&techs, &nobody, words)), "no change");
    assert!(editing.press_trigger(Press::Field(Field::Frozen, 1), &mut choice, &techs));
    assert!(editing.rename_default_object(&choice, (&techs, &nobody, words)), "renamed");
    assert_eq!(name_of(&editing, &choice), "<None>", "checked again, no unit chosen");
    let lists = super::triggers::Lists::read(editing.triggers.as_ref().unwrap()).unwrap();
    let exists = lists.conditions.iter().filter(|c| c.name == b"<None> Exists").count();
    assert_eq!(exists, 1, "the Exists condition is named with it");
}

/// With the user's data, the trigger form's combo boxes open and close, scroll within their
/// lines, and a line pressed sets the field and closes the list; an edit box takes the digits
/// typed on Return; and the selected units' list box scrolls by lines, held within its pages.
#[test]
fn the_trigger_forms_widgets_open_scroll_and_choose() {
    use super::combos::{TechLine, Which};
    use super::trigger_form::{Choice, Field, Press, Text};
    use super::triggers::Pool;
    let Some((mut editing, _copy)) = waterloo("widgets") else { return };
    let filters: Vec<TechLine> =
        (0..20).map(|id| TechLine { id, name: format!("F{id}") }).collect();
    let techs = TechLists { filters, ..TechLists::default() };
    assert_eq!(techs.lines(Which::Filter).len(), 20, "twenty lines");
    let mut choice = Choice::default();
    editing.press_trigger(Press::Page(Pool::Object), &mut choice, &techs);
    assert!(editing.press_trigger(Press::New, &mut choice, &techs), "an object made");
    let filter = |editing: &Editing, choice: &Choice| {
        let lists = super::triggers::Lists::read(editing.triggers.as_ref().unwrap()).unwrap();
        lists.objects[choice.picked[Pool::Object.slot()] as usize].type_filter
    };
    editing.press_trigger(Press::Open(Field::TypeFilter), &mut choice, &techs);
    assert_eq!(choice.open, Some((Field::TypeFilter, 0)), "opened at the line held");
    editing.press_trigger(Press::ListScroll(5), &mut choice, &techs);
    assert_eq!(choice.open, Some((Field::TypeFilter, 5)), "scrolled five lines");
    editing.press_trigger(Press::ListScroll(50), &mut choice, &techs);
    assert_eq!(choice.open, Some((Field::TypeFilter, 12)), "held at the last page");
    editing.press_trigger(Press::ListScroll(-50), &mut choice, &techs);
    assert_eq!(choice.open, Some((Field::TypeFilter, 0)), "and the first");
    assert!(editing.press_trigger(Press::Choose(Field::TypeFilter, 9), &mut choice, &techs));
    assert_eq!(filter(&editing, &choice), 9, "the line chosen");
    assert_eq!(choice.open, None, "a choice closes the list");
    editing.press_trigger(Press::Open(Field::TypeFilter), &mut choice, &techs);
    assert_eq!(choice.open, Some((Field::TypeFilter, 5)), "reopened with the held line shown");
    editing.press_trigger(Press::Open(Field::TypeFilter), &mut choice, &techs);
    assert_eq!(choice.open, None, "the drop button again closes it");
    editing.press_trigger(Press::Open(Field::TypeFilter), &mut choice, &techs);
    editing.press_trigger(Press::Page(Pool::Area), &mut choice, &techs);
    assert_eq!(choice.open, None, "another press closes it");
    editing.press_trigger(Press::Page(Pool::Object), &mut choice, &techs);
    editing.press_trigger(Press::Type(Text::Number(Field::CountMax)), &mut choice, &techs);
    assert!(choice.typing.is_some(), "typing into the edit box");
    choice.typing.as_mut().unwrap().1 = "7".to_owned();
    assert!(editing.type_trigger_text(&mut choice), "written");
    let lists = super::triggers::Lists::read(editing.triggers.as_ref().unwrap()).unwrap();
    assert_eq!(lists.objects[choice.picked[Pool::Object.slot()] as usize].count_max, 7);
    editing.press_trigger(Press::ListScroll(3), &mut choice, &techs);
    assert_eq!(choice.units_top, 0, "no units, nothing to scroll");
}

/// With the user's data, picking an area on the map sets the area's rectangle from the tiles the
/// drag covers, ordered as `FUN_005980f4` orders them, and a region kind (a point pick) sets
/// the anchor alone (0056d919); the saved chunk holds both.
#[test]
fn an_area_picked_on_the_map_sets_its_rectangle() {
    use super::trigger_form::{AreaPick, Press};
    use super::triggers::Pool;
    let Some((mut editing, copy)) = waterloo("area-pick") else { return };
    let mut choice = super::trigger_form::Choice::default();
    editing.press_trigger(Press::Page(Pool::Area), &mut choice, &TechLists::default());
    assert!(editing.press_trigger(Press::New, &mut choice, &TechLists::default()), "an area made");
    let at = choice.picked[Pool::Area.slot()] as usize;
    let pick = editing.area_pick(&choice).expect("an area page with an area");
    assert!(!pick.point, "a new area is a rectangle");
    let drag = AreaPick { start: Some((9, 4)), end: (3, 12), ..pick };
    assert_eq!(drag.tiles(), Some((3, 4, 9, 12)), "ordered");
    assert_eq!(editing.area_center(&choice), None, "a new area has no place (005a9d7b)");
    assert!(editing.set_area(&choice, &drag), "set");
    let read = |editing: &Editing| {
        let lists = super::triggers::Lists::read(editing.triggers.as_ref().unwrap()).unwrap();
        let a = lists.areas[at];
        let flags = (a.flag_68, a.anchor_set);
        ([a.x_min, a.y_min, a.x_max, a.y_max], [a.anchor_x, a.anchor_y], flags)
    };
    assert_eq!(read(&editing), ([3.0, 4.0, 9.0, 12.0], [0.0, 0.0], (1, 0)), "a rectangle");
    let point = AreaPick { start: Some((7, 8)), end: (1, 1), point: true };
    assert!(editing.set_area(&choice, &point), "set");
    assert_eq!(read(&editing), ([3.0, 4.0, 9.0, 12.0], [7.0, 8.0], (1, 1)), "a point too");
    assert!(!editing.set_area(&choice, &AreaPick { start: None, ..point }), "no press, no area");
    let (_, _, bytes) = saved_chunks(&editing, &copy);
    let saved = saved_triggers(&bytes);
    let lists = super::triggers::Lists::read(&saved).unwrap();
    assert_eq!(lists.areas[at].x_max, 9.0, "saved");
}

/// With the user's data, the ghost of a class armed for the first player is a footprint at the
/// class's size on the tile under the mouse, centred as the placement is.
#[test]
fn the_ghost_covers_the_footprint_the_placement_uses() {
    let Some((mut editing, _copy)) = waterloo("ghost") else { return };
    let words = super::Words::load(&root(), 8);
    let building = words.units.iter().find(|l| l.filter == 3 && l.players).expect("a building");
    let ghost = editing.ghost((1, building.class), ((30, 30), None));
    let Some(ghost) = ghost else { return };
    assert!((1..=16).contains(&ghost.side), "a footprint of the class's size");
    assert!(ghost.corner.0 <= 30 && 30 < ghost.corner.0 + ghost.side, "the tile is covered");
    assert!(ghost.corner.1 <= 30 && 30 < ghost.corner.1 + ghost.side, "the tile is covered");
}

/// With the user's data, the ghost of a class carries the class's model, half opaque, standing
/// at the centre of its footprint; and a wall of seven tiles armed with a first click shows one
/// ghost on each tile of its line.
#[test]
fn the_ghost_stands_as_the_class_model_and_a_wall_shows_a_ghost_a_tile() {
    let Some((mut editing, _copy)) = waterloo("ghost-model") else { return };
    let words = super::Words::load(&root(), 8);
    let building = words.units.iter().find(|l| l.filter == 3 && l.players).expect("a building");
    let Some(ghost) = editing.ghost((1, building.class), ((30, 30), None)) else { return };
    let Some(model) = ghost.model else { return };
    let centre = super::placing::ghost_centre(ghost.corner, ghost.side);
    assert_eq!((model.x, model.y), centre, "at the footprint's centre");
    assert_eq!(model.opacity, super::placing::GHOST_OPACITY, "translucent");
    let wall =
        words.units.iter().find(|l| l.builder(&words.wall_techs) == super::placing::Builder::Wall);
    let Some(wall) = wall else { return };
    let ghosts = editing.wall_ghosts((1, wall.class), ((20, 20), (26, 20)));
    assert!(ghosts.is_empty() || ghosts.len() == 7, "a ghost on each of the seven tiles");
    assert!(ghosts.iter().all(|g| g.opacity == super::placing::GHOST_OPACITY));
}

/// A test play writes the scenario beside the original under its own name and starts a game on
/// it with the editor's flag, which makes the options form's Exit say Return to Editor.
#[test]
fn a_test_play_starts_a_game_flagged_as_the_editors() {
    let target = super::test_target("game/campaigns/X/waterloo.scn");
    assert_eq!(target, "game/campaigns/X/waterloo.test.scn");
    assert_eq!(super::test_target("map"), "map.test.scn", "a name without the extension");
    let arguments = super::test_arguments(&target);
    assert_eq!(arguments, ["--scenario", &target, "--from-editor"]);
}

/// 8 MB, less what the frames above an edit take on the main thread (`main`, the editor's run,
/// its event loop and frame). The program's main thread has four times that (`build.rs`); these
/// tests keep to the old size, so that growth is noticed long before it could overflow.
const EDIT_STACK_BYTES: usize = (8 << 20) - (512 << 10);

/// The editor runs on the main thread: the live world it builds for an edit
/// (`Editing::with_world`) must fit there. This builds it on a thread with that stack (an
/// explicit size, which `RUST_MIN_STACK` does not raise) and reads the units back. The dev
/// build's frames are larger than the release build's; holding the world by value in
/// `with_world` fails it.
#[test]
fn the_live_world_fits_the_main_threads_stack() {
    let Some((mut editing, copy)) = waterloo("main-stack") else { return };
    let editing = std::thread::Builder::new()
        .stack_size(EDIT_STACK_BYTES)
        .spawn(move || {
            let units = editing.with_world(|world| world.units().len()).unwrap();
            assert!(units > 0, "Waterloo's armies");
            editing
        })
        .unwrap()
        .join()
        .expect("the live world fits the main thread's stack");
    drop(editing);
    std::fs::remove_file(copy).unwrap();
}

/// A random map's world, every seat taken, is made on that stack as well: a LAN game's is made by
/// the same `agreed_game::world`, whose frames are others than a scenario's.
#[test]
fn a_random_maps_world_fits_the_main_threads_stack() {
    const EIGHT_SEATS: &str = "map=0;size=4;start=5;end=13;resources=2;victory=1;wonders=3;\
        population=1200;variant=0;difficulty=1;speed=1;seed=2024;\
        lobby=0.000000.5,5,5,5,5,5,5,5.11111111;\
        slots=H.0.0.0/C.1.1.0/C.2.2.0/C.3.3.0/C.4.4.0/C.5.5.0/C.6.6.0/C.7.7.0";
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if !root.join("game/data/db").is_dir() {
        eprintln!("no game data; skipping");
        return;
    }
    let making = std::thread::Builder::new().stack_size(EDIT_STACK_BYTES).spawn(move || {
        let arguments = ["--random-map", EIGHT_SEATS].map(str::to_owned);
        let options = crate::parse(&arguments).unwrap();
        let (_, _, (sim, _, _)) = crate::load_sources(&root, &options).unwrap();
        let mut sim = sim.expect("a game");
        let world = sim.world().unwrap();
        assert_eq!(world.player_count(), 9, "eight seats and the world's own");
    });
    making.unwrap().join().expect("the world is made on the main thread's stack");
}

/// A game is saved and loaded on the main thread too, where a load keeps copies of what it reads
/// (the patrol groups, a unit's goals) until all of it is known to be sound.
/// Waterloo is saved, played for a second and loaded back on that stack.
#[test]
fn a_save_and_its_load_fit_the_main_threads_stack() {
    let Some((mut editing, copy)) = waterloo("save-stack") else { return };
    let playing = std::thread::Builder::new().stack_size(EDIT_STACK_BYTES).spawn(move || {
        editing.with_world(|world| {
            let (tick, saved) = (world.tick(), crate::snapshot(world, None));
            let sum = world.checksum();
            for _ in 0..20 {
                world.step();
            }
            assert_ne!(world.tick(), tick, "played on");
            game::save::load_game(world, None, &saved).unwrap();
            assert_eq!((world.tick(), world.checksum()), (tick, sum), "back where it was");
        })
    });
    playing.unwrap().join().expect("a load fits the main thread's stack").unwrap();
    std::fs::remove_file(copy).unwrap();
}

/// A game's ticks run on the main thread too, and an order to a whole army has the largest frames
/// of any: its clusters and the waypoints of every member stand on the stack, a megabyte for the
/// most units a group takes, however many it has. The largest army of Waterloo is sent to another
/// player's and the game played for five seconds on that stack; units of it walk.
#[test]
fn a_whole_armys_move_fits_the_main_threads_stack() {
    let Some((mut editing, copy)) = waterloo("army-stack") else { return };
    let playing = std::thread::Builder::new().stack_size(EDIT_STACK_BYTES).spawn(move || {
        editing.with_world(|world| {
            let army = |player: u8| -> Vec<game::units::Unit> {
                let own = world.units().iter().filter(|u| u.alive && u.owner == player);
                own.filter(|u| world.kind(u.owner, u.class).attack > 0.0).copied().collect()
            };
            let mut armies: Vec<_> = (1..=8).map(|player| (player, army(player))).collect();
            armies.sort_by_key(|(_, units)| std::cmp::Reverse(units.len()));
            let (player, units) = armies[0].clone();
            let to = armies[1].1[0];
            assert!(units.len() > 60, "an army: {}", units.len());
            for (at, unit) in units.iter().enumerate() {
                let first = if at == 0 { game::group_move::FIRST } else { 0 };
                let last = if at + 1 == units.len() { game::group_move::LAST } else { 0 };
                let action = game::command::Action::GroupMove {
                    unit: unit.id,
                    x: to.x.to_bits(),
                    y: to.y.to_bits(),
                    yaw: 0,
                    settings: u16::from(first | last),
                };
                let sequence = u32::try_from(at).unwrap();
                let tick = world.tick();
                let order = game::command::Command { tick, player, sequence, action };
                world.submit(order).unwrap();
            }
            for _ in 0..100 {
                world.step();
            }
            let walked = |u: &&game::units::Unit| {
                world.unit(u.id).is_some_and(|now| (now.x, now.y) != (u.x, u.y))
            };
            assert!(units.iter().filter(walked).count() > 30, "the army walks");
        })
    });
    playing.unwrap().join().expect("the army's order fits the main thread's stack").unwrap();
    std::fs::remove_file(copy).unwrap();
}

/// With the user's data, the unit list box chooses a line on a press and starts the placement on
/// a press of the line already chosen (`OnLineActivated` 00589993) or on Enter; a change of the
/// list's owner while a class is being placed starts it again on the new first line
/// (`RestartPlacement` 0058bd07), and Place with nothing armed arms the chosen line's class.
#[test]
fn the_unit_list_chooses_activates_and_restarts() {
    let Some((editing, _)) = waterloo("unit-list") else { return };
    let words = super::Words::load(&root(), editing.world.colours.len());
    let mut brush = super::Brush::new(&editing, &words);
    brush.owner = 0;
    let shown = super::placing::shown(&words.units, 0, brush.filter, brush.sort);
    assert!(shown.len() >= 2, "the world's list has lines");
    let (first, second) = (shown[0].class, shown[1].class);
    super::step_list(&Action::UnitPick(1), &mut brush, &words);
    assert_eq!((brush.unit_line, brush.placing), (1, None), "a press on a new line chooses it");
    super::step_list(&Action::UnitPick(1), &mut brush, &words);
    assert_eq!(brush.placing, Some(second), "a press on the chosen line activates it");
    super::step_list(&Action::UnitPick(0), &mut brush, &words);
    assert_eq!(brush.placing, Some(second), "choosing another line leaves the armed class");
    super::step_list(&Action::Place, &mut brush, &words);
    assert_eq!(brush.placing, Some(first), "Place arms the chosen line");
    super::step_list(&Action::UnitSort(1), &mut brush, &words);
    assert_eq!(brush.unit_line, 0, "a refilled list chooses its first line");
    assert!(brush.placing.is_some(), "the placement started again");
    brush.placing = None;
    super::step_list(&Action::UnitFilter(1), &mut brush, &words);
    assert_eq!(brush.placing, None, "nothing armed, nothing restarted");
    let rows = super::unit_rows(&brush, &words);
    assert!(
        rows.len() <= super::units_page::ROWS && rows.first().is_none_or(|r| r.0 == 0),
        "a window"
    );
}

/// With the user's data, a mouse press while a trigger's name is being typed writes the typed
/// name into the scenario before anything else happens, as `EESETriggerScreen::CommitCurrentPanel`
/// (0056cc40) does before a list, page or selection change; a press with nothing typed does
/// not change the triggers.
#[test]
fn a_press_commits_the_text_typed_on_the_trigger_screen() {
    use super::trigger_form::{Press, Text};
    use super::triggers::{Lists, Pool};
    let Some((mut editing, _copy)) = waterloo("press-commits") else { return };
    let words = super::Words::load(&root(), editing.world.colours.len());
    let mut brush = super::Brush::new(&editing, &words);
    let tech = TechLists::default();
    editing.press_trigger(Press::New, &mut brush.trigger, &tech);
    editing.press_trigger(Press::Type(Text::Name), &mut brush.trigger, &tech);
    brush.trigger.typing.as_mut().unwrap().1 = "Typed and pressed away".to_owned();
    let camera = view::scene::Camera::top_down((8.0, 8.0, 0.0), 4.0);
    brush.tab = Tab::Triggers;
    let press = platform::Event::MouseDown { button: platform::Button::Right, x: 0, y: 0 };
    super::handle(&press, &mut editing, &mut brush, (&camera, &words, "x.scn"));
    assert!(brush.trigger.typing.is_none(), "the typing ended");
    let lists = Lists::read(editing.triggers.as_ref().unwrap()).unwrap();
    let at = brush.trigger.picked[Pool::Trigger.slot()] as usize;
    assert_eq!(lists.name(Pool::Trigger, u32::try_from(at).unwrap()), "Typed and pressed away");
}

/// With the user's data, the Game condition's elapsed-time boxes keep the start from passing the
/// end (`EESETSCTGame::ReadControls` 0056fbff): raising the start past the end leaves it at the
/// end, and lowering the end below the start takes the start down with it.
#[test]
fn the_elapsed_time_start_never_passes_the_end() {
    use super::trigger_form::{Field, Press};
    use super::triggers::{Lists, Pool};
    let Some((mut editing, _copy)) = waterloo("window") else { return };
    let tech = TechLists::default();
    let mut choice = super::trigger_form::Choice::default();
    editing.press_trigger(Press::Page(Pool::Condition), &mut choice, &tech);
    assert!(editing.press_trigger(Press::New, &mut choice, &tech), "a condition made");
    let read = |editing: &Editing, choice: &super::trigger_form::Choice| {
        let lists = Lists::read(editing.triggers.as_ref().unwrap()).unwrap();
        let at = choice.picked[Pool::Condition.slot()] as usize;
        (lists.conditions[at].window_start_seconds, lists.conditions[at].window_end_seconds)
    };
    assert!(editing.press_trigger(Press::Field(Field::WindowEnd, 1), &mut choice, &tech));
    let (start, end) = read(&editing, &choice);
    assert!(end > 0 && start == 0, "the end raised first");
    editing.press_trigger(Press::Field(Field::WindowStart, 1), &mut choice, &tech);
    editing.press_trigger(Press::Field(Field::WindowStart, 1), &mut choice, &tech);
    editing.press_trigger(Press::Field(Field::WindowStart, 1), &mut choice, &tech);
    let (start, end_now) = read(&editing, &choice);
    assert_eq!((start <= end_now, end_now), (true, end), "the start held at the end");
    assert!(editing.press_trigger(Press::Field(Field::WindowEnd, -1), &mut choice, &tech));
    let (start, end) = read(&editing, &choice);
    assert!(start <= end, "the start follows the end down");
}

/// With the user's data, a right click on a unit in the units tab deletes it and leaves the map
/// as it was, and a right drag deletes nothing and turns the chosen unit to the way dragged
/// (`EESEUICCommandUnits`, slots 34, 16 and 18).
#[test]
fn a_right_click_deletes_a_unit_and_a_right_drag_turns_the_chosen_one() {
    let Some((mut editing, copy)) = waterloo("right-button") else { return };
    let words = super::Words::load(&root(), editing.world.colours.len());
    let mut brush = super::Brush::new(&editing, &words);
    brush.tab = Tab::Units;
    let map = editing.world.map_chunk().to_vec();
    let size = crate::display::frame();
    let over = |editing: &mut Editing, camera: &view::scene::Camera, id: u32| {
        let body = editing.with_world(|w| w.model_sphere(id)).unwrap()?.0;
        let at = camera.projector(size.0, size.1).project(body)?;
        #[allow(clippy::cast_possible_truncation, reason = "a pixel")]
        Some((at.0 as i32, at.1 as i32))
    };
    // A unit that turns and that the pointer finds: not a gate, which the original's passes by.
    let turning: Vec<u32> = editing.ids.iter().copied().filter(|id| editing.turns(*id)).collect();
    let mut found = None;
    for id in turning.into_iter().step_by(5).take(40) {
        let unit = editing.placed[editing.drawn(id).unwrap()];
        let camera = view::scene::Camera::perspective((unit.x, unit.y), 0.0, 1.0);
        // On the Units tab's view of the map, right of its column (`map_view`).
        let on_view = |at: &(i32, i32)| !brush.shown_tab().holds(panel::to_design(*at, size));
        let at = over(&mut editing, &camera, id).filter(on_view);
        let under = at.and_then(|at| editing.unit_under(&camera, at));
        if under.is_some() {
            found = Some((id, unit, camera));
            break;
        }
    }
    let (target, unit, camera) = found.expect("a unit under the pointer");
    let middle = (i32::try_from(size.0 / 2).unwrap(), i32::try_from(size.1 / 2).unwrap());
    let send = |editing: &mut Editing, brush: &mut super::Brush, event: platform::Event| {
        super::handle(&event, editing, brush, (&camera, &words, "x.scn"))
    };
    let right = platform::Button::Right;
    let down = |(x, y): (i32, i32)| platform::Event::MouseDown { button: right, x, y };
    let up = |(x, y): (i32, i32)| platform::Event::MouseUp { button: right, x, y };
    brush.selection.click(super::selection::Click::Select, Some((target, false)));
    let count = editing.ids.len();
    let far = (middle.0 + 120, middle.1);
    send(&mut editing, &mut brush, down(middle));
    send(&mut editing, &mut brush, platform::Event::MouseMoved { x: far.0, y: far.1 });
    assert!(brush.right.turning(), "a drag");
    send(&mut editing, &mut brush, up(far));
    assert_eq!(editing.ids.len(), count, "a drag deletes nothing");
    let turned = editing.placed[editing.drawn(target).unwrap()].rotation;
    assert_ne!(turned, unit.rotation, "the chosen unit turned");
    let body = over(&mut editing, &camera, target).expect("in view");
    let victim = editing.unit_under(&camera, body).expect("the unit in view");
    send(&mut editing, &mut brush, down(body));
    send(&mut editing, &mut brush, up(body));
    let place = panel::to_design(body, size);
    assert!(editing.drawn(victim).is_none(), "the unit clicked at {place:?} is deleted");
    assert_eq!(editing.world.map_chunk(), &map[..], "and the ground is as it was");
    let (_, players, _) = saved_chunks(&editing, &copy);
    assert!(!saved_units(&players).contains_key(&victim), "and gone from the file");
    assert!(editing.step_back() && editing.drawn(victim).is_some(), "one step back");
    assert!(editing.step_back(), "and the turn is one more");
    let back = editing.placed[editing.drawn(target).unwrap()].rotation;
    assert_eq!(back, unit.rotation, "as it stood");
}

/// With the user's data, a right click on bare ground a tile and a half from a unit deletes
/// nothing, though the nearest unit is within the two tiles the port once reached; with two
/// units side by side each is deleted by a click on its own body and the other stays; and a
/// step back brings each back (`EESEUICCommandUnits::MouseRButtonUp` 005870e0: the unit
/// `FUN_0050ec37` finds, or none).
#[test]
fn a_right_click_deletes_only_the_unit_under_the_pointer() {
    let Some((mut editing, copy)) = waterloo("right-empty") else { return };
    let words = super::Words::load(&root(), editing.world.colours.len());
    let mut brush = super::Brush::new(&editing, &words);
    brush.tab = Tab::Units;
    let side = editing.world.map().unwrap().side();
    // A foot soldier of one tile, and ground with nothing for eight tiles around for two.
    let class = editing
        .with_world(|w| {
            let soldier = |u: &&game::units::Unit| {
                let kind = w.kind(u.owner, u.class);
                kind.unit_class == 5 && kind.tile_size < 2
            };
            w.units().iter().find(soldier).map(|u| u.class)
        })
        .unwrap()
        .expect("a soldier");
    let bare = |editing: &Editing, (x, y): (u32, u32)| {
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let (x, y) = (x as f32, y as f32);
        editing.placed.iter().all(|p| (p.x - x).abs().max((p.y - y).abs()) > 8.0)
    };
    let spots: Vec<(u32, u32)> = (12..side - 12)
        .step_by(2)
        .flat_map(|y| (12..side - 12).step_by(2).map(move |x| (x, y)))
        .filter(|at| bare(&editing, *at))
        .collect();
    // One world for the whole sweep: making one for each tile takes minutes.
    let spot = editing.with_world(|w| {
        spots.into_iter().find(|(x, y)| {
            let at = (i32::try_from(*x).unwrap(), i32::try_from(*y).unwrap());
            let free = |x| super::placing::site(w, &[], (1, class), ((x, at.1), None)).is_some();
            (at.0 - 2..=at.0 + 4).all(free)
        })
    });
    let (x, y) = spot.unwrap().expect("bare ground for two");
    // Two tiles apart: closer, the second one's ghost overlaps the first.
    let units = [x, x + 2].map(|x| {
        let placed = editing.place_waiting((1, class), ((x, y), None), 1);
        placed.expect("a soldier placed").0
    });
    #[allow(clippy::cast_precision_loss, reason = "a small map")]
    let centre = (x as f32 + 1.5, y as f32 + 0.5);
    let camera = view::scene::Camera::perspective(centre, 0.0, 1.0);
    let size = crate::display::frame();
    let pixel = |point: [f32; 3]| {
        let at = camera.projector(size.0, size.1).project(point).expect("in view");
        #[allow(clippy::cast_possible_truncation, reason = "a pixel")]
        (at.0 as i32, at.1 as i32)
    };
    let click = |editing: &mut Editing, brush: &mut super::Brush, (x, y): (i32, i32)| {
        let button = platform::Button::Right;
        for event in
            [platform::Event::MouseDown { button, x, y }, platform::Event::MouseUp { button, x, y }]
        {
            super::handle(&event, editing, brush, (&camera, &words, "x.scn"));
        }
    };
    let before = (editing.players.clone(), editing.ids.clone(), editing.undo.len());
    let ground = |editing: &mut Editing, at: (f32, f32)| {
        editing.world.map().unwrap().height_at(at.0, at.1).unwrap_or(0.0)
    };
    for away in [(-1.5f32, 0.0f32), (3.5, 0.0), (1.0, -1.5)] {
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let spot = (x as f32 + 0.5 + away.0, y as f32 + 0.5 + away.1);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a tile")]
        let near = editing.pick((spot.0 as u32, spot.1 as u32));
        assert!(near.is_some(), "a unit stands within two tiles of {spot:?}");
        let height = ground(&mut editing, spot);
        click(&mut editing, &mut brush, pixel([spot.0, spot.1, height]));
        assert_eq!(editing.ids, before.1, "bare ground at {spot:?} deletes nothing");
    }
    assert_eq!((&editing.players, editing.undo.len()), (&before.0, before.2), "and is no edit");
    for (own, other) in [(units[0], units[1]), (units[1], units[0])] {
        let body = editing.with_world(|w| w.model_sphere(own)).unwrap().expect("a model").0;
        click(&mut editing, &mut brush, pixel(body));
        assert!(editing.drawn(own).is_none(), "the unit clicked is deleted");
        assert!(editing.drawn(other).is_some(), "the one beside it stays");
        assert!(editing.step_back(), "one edit");
        assert_eq!(editing.players, before.0, "and back as it was");
    }
    let _ = saved_chunks(&editing, &copy);
    // The editor's picker lists ambient objects too, which a game's does not (0050f6e2).
    let ambient: Vec<u32> = editing
        .with_world(|w| {
            let listed =
                |u: &&game::units::Unit| u.alive && w.kind(u.owner, u.class).unit_class == 0;
            w.units().iter().filter(listed).map(|u| u.id).take(12).collect()
        })
        .unwrap();
    let reached = ambient.iter().any(|id| {
        let Some(at) = editing.drawn(*id) else { return false };
        let unit = editing.placed[at];
        let camera = view::scene::Camera::perspective((unit.x, unit.y), 0.0, 1.0);
        let body = editing.with_world(|w| w.model_sphere(*id)).unwrap();
        let Some((body, _)) = body else { return false };
        let Some(at) = camera.projector(size.0, size.1).project(body) else { return false };
        #[allow(clippy::cast_possible_truncation, reason = "a pixel")]
        let at = (at.0 as i32, at.1 as i32);
        editing.unit_under(&camera, at) == Some(*id)
    });
    assert!(ambient.is_empty() || reached, "an ambient object under the pointer");
}

/// With the user's data, in the triggers tab a click on the map above the form chooses the unit
/// under the pointer, and a second one at once every unit of its class and owner in view, for
/// the object page to take (`EESEUICTriggerSelectUnits` 0058725b, 005871b2).
#[test]
fn the_trigger_screen_chooses_units_on_the_map() {
    let Some((mut editing, copy)) = waterloo("trigger-units") else { return };
    std::fs::remove_file(&copy).unwrap();
    let words = super::Words::load(&root(), editing.world.colours.len());
    let mut brush = super::Brush::new(&editing, &words);
    super::show_tab(Tab::Triggers, &mut editing, &mut brush);
    let size = crate::display::frame();
    // The map's view starts at the frame's corner here, so its pixels are the frame's.
    let view = editing.reframe(&brush, size).size();
    let classes = editing.unit_classes();
    // A unit of a class its owner has several of, whose own body the pointer finds.
    let mut found = None;
    for at in (0..editing.ids.len()).step_by(7) {
        let (id, unit) = (editing.ids[at], editing.placed[at]);
        // Looking a little past it, so that it stands above the form.
        let camera = view::scene::Camera::perspective((unit.x, unit.y - 6.0), 0.0, 1.0);
        let body = editing.with_world(|w| w.model_sphere(id)).unwrap();
        let Some((body, _)) = body else { continue };
        let Some(pixel) = camera.projector(view.0, view.1).project(body) else { continue };
        #[allow(clippy::cast_possible_truncation, reason = "a pixel")]
        let pixel = (pixel.0 as i32, pixel.1 as i32);
        let above = panel::to_design(pixel, size).1 < Tab::Triggers.top();
        if !above || editing.unit_under(&camera, pixel) != Some(id) {
            continue;
        }
        let mut alone = super::Brush::new(&editing, &words);
        alone.tab = Tab::Triggers;
        if editing.choose_alike(&mut alone, &camera, id) > 1 {
            found = Some((id, camera, pixel));
            break;
        }
    }
    let (id, camera, (x, y)) = found.expect("a unit with others like it");
    let button = platform::Button::Left;
    let click = |editing: &mut Editing, brush: &mut super::Brush| {
        for event in
            [platform::Event::MouseDown { button, x, y }, platform::Event::MouseUp { button, x, y }]
        {
            super::handle(&event, editing, brush, (&camera, &words, "x.scn"));
        }
        brush.selection.ids().to_vec()
    };
    assert!(click(&mut editing, &mut brush).is_empty(), "the trigger page chooses none");
    use super::trigger_form::{Field, Press};
    let press = |press: Press, editing: &mut Editing, brush: &mut super::Brush| {
        super::trigger_press(press, editing, brush, &words);
    };
    press(Press::Page(super::triggers::Pool::Object), &mut editing, &mut brush);
    press(Press::New, &mut editing, &mut brush);
    assert_eq!(editing.object_units(&brush.trigger), Some((vec![], true)), "on the map, none yet");
    assert_eq!(click(&mut editing, &mut brush), [id], "the unit clicked");
    assert_eq!(editing.object_units(&brush.trigger), Some((vec![id], true)), "the object's");
    let alike = click(&mut editing, &mut brush);
    assert!(alike.len() > 1 && alike.contains(&id), "and all like it");
    assert!(alike.iter().all(|o| classes[o] == classes[&id] && o >> 24 == id >> 24), "only those");
    assert_eq!(editing.object_units(&brush.trigger), Some((alike.clone(), true)), "all of them");
    // Object Specification takes no click; another page has none chosen, and coming back the
    // object's units are again (005822ec).
    press(Press::Field(Field::Frozen, 1), &mut editing, &mut brush);
    moving_on(&mut brush);
    assert_eq!(click(&mut editing, &mut brush), alike, "as they were");
    press(Press::Page(super::triggers::Pool::Area), &mut editing, &mut brush);
    assert!(brush.selection.ids().is_empty(), "none chosen on the area page");
    press(Press::Page(super::triggers::Pool::Object), &mut editing, &mut brush);
    assert_eq!(brush.selection.ids(), alike, "the object's units again");
}

/// Forgets the last click, so that the next is no double click.
fn moving_on(brush: &mut super::Brush) {
    super::moving::forget_old_click(brush);
    brush.clicked = None;
}

/// With the user's data, an area is drawn on the trigger screen's map with no button pressed
/// first (`EESETSArea::HandleMouse` 0056dccf): a drag sets the rectangle between its two tiles,
/// and, for a kind that takes a tile, the tile where the button goes up is the point; the page
/// highlights it.
#[test]
fn the_area_page_draws_its_area_on_the_map() {
    use super::trigger_form::{Field, Press};
    use super::triggers::Pool;
    let Some((mut editing, copy)) = waterloo("area-draw") else { return };
    std::fs::remove_file(&copy).unwrap();
    let words = super::Words::load(&root(), editing.world.colours.len());
    let mut brush = super::Brush::new(&editing, &words);
    super::show_tab(Tab::Triggers, &mut editing, &mut brush);
    let size = crate::display::frame();
    editing.reframe(&brush, size);
    super::trigger_press(Press::Page(Pool::Area), &mut editing, &mut brush, &words);
    super::trigger_press(Press::New, &mut editing, &mut brush, &words);
    #[allow(clippy::cast_precision_loss, reason = "a small map")]
    let middle = editing.world.map().unwrap().side() as f32 / 2.0;
    let camera = view::scene::Camera::top_down((middle, middle, 0.0), 4.0);
    let at = |share: i32| {
        let (w, h) = editing.view.size();
        (i32::try_from(w).unwrap() * share / 8, i32::try_from(h).unwrap() * share / 8)
    };
    let (from, to) = (at(2), at(5));
    let button = platform::Button::Left;
    let drag = |editing: &mut Editing, brush: &mut super::Brush| {
        for event in [
            platform::Event::MouseDown { button, x: from.0, y: from.1 },
            platform::Event::MouseMoved { x: to.0, y: to.1 },
            platform::Event::MouseUp { button, x: to.0, y: to.1 },
        ] {
            super::handle(&event, editing, brush, (&camera, &words, "x.scn"));
        }
    };
    let tiles = [from, to].map(|at| editing.tile_under(&camera, at, false).expect("ground"));
    assert_ne!(tiles[0], tiles[1], "a drag over tiles");
    drag(&mut editing, &mut brush);
    #[allow(clippy::cast_precision_loss, reason = "tiles of a small map")]
    let float = |t: (u32, u32)| (t.0 as f32, t.1 as f32);
    let [a, b] = tiles.map(float);
    let drawn = (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1));
    assert_eq!(editing.area_place(&brush.trigger), Some(drawn), "the rectangle dragged");
    let shown = super::highlight(&mut editing, &brush, &camera, ((0, 0), size));
    assert!(shown.is_some(), "highlighted");
    super::trigger_press(Press::Choose(Field::AreaKind, 2), &mut editing, &mut brush, &words);
    assert_eq!(editing.area_place(&brush.trigger), None, "no town tile yet");
    drag(&mut editing, &mut brush);
    assert_eq!(editing.area_place(&brush.trigger), Some((b.0, b.1, b.0, b.1)), "where it ended");
}

/// With the user's data, a step back after a right click's delete brings a unit back with what
/// the delete took with it: a carrier with its passengers, and a gate's or an airport's chain
/// whole (`DeleteComplexUnit` 00596913 takes both). The original's own Undo brings nothing
/// back: no editor action joins its undo queue (`+8` is 0 in every constructor, and their
/// undo slot is empty), so this is the port's.
#[test]
fn undo_brings_back_a_deleted_unit_with_its_chain_and_occupants() {
    let Some((mut editing, copy)) = waterloo("right-undo") else { return };
    let words = super::Words::load(&root(), editing.world.colours.len());
    let mut brush = super::Brush::new(&editing, &words);
    let mut entries = Vec::new();
    scenario::players::read(&editing.players, &mut |_| {}, &mut |u| entries.push(u)).unwrap();
    let named = scenario::players::Links::names;
    let chained = entries.iter().find(|u| u.complex && named(u.links.next));
    let carrier = entries.iter().find(|u| u.complex && u.links.occupant_count > 0);
    for unit in [chained, carrier].into_iter().flatten() {
        let before = (editing.players.clone(), editing.ids.clone());
        assert!(editing.delete_chosen(&mut brush, &[unit.unit_id]), "deleted");
        let left = saved_units(&editing.players);
        assert!(!left.contains_key(&unit.unit_id), "the unit is gone");
        assert!(!named(unit.links.next) || !left.contains_key(&unit.links.next), "and its chain");
        assert!(left.len() < entries.len(), "with what it held");
        assert!(editing.step_back(), "one edit");
        assert_eq!((&editing.players, &editing.ids), (&before.0, &before.1), "all back");
    }
    assert!(entries.len() > 2, "a scenario with units");
    let _ = saved_chunks(&editing, &copy);
}

/// With the user's data, a right drag upward in the elevation tab raises the tile pressed, as
/// one edit, and in the terrain tab the right button changes nothing.
#[test]
fn a_right_drag_pulls_the_ground_up() {
    let Some((mut editing, _copy)) = waterloo("right-pull") else { return };
    let words = super::Words::load(&root(), editing.world.colours.len());
    let mut brush = super::Brush::new(&editing, &words);
    let map = editing.world.map_chunk().to_vec();
    #[allow(clippy::cast_precision_loss, reason = "a small map")]
    let side = editing.world.map().unwrap().side() as f32;
    let camera = view::scene::Camera::perspective((side / 2.0, side / 2.0), 0.0, 1.0);
    let size = crate::display::frame();
    let (x, y) = (i32::try_from(size.0 / 2).unwrap(), i32::try_from(size.1 / 2).unwrap());
    let button = platform::Button::Right;
    let drag = [
        platform::Event::MouseDown { button, x, y },
        platform::Event::MouseMoved { x, y: y - 60 },
        platform::Event::MouseMoved { x, y: y - 90 },
        platform::Event::MouseUp { button, x, y: y - 90 },
    ];
    for tab in [Tab::Terrain, Tab::Elevation] {
        brush.tab = tab;
        let tile = editing.tile_under(&camera, (x, y), false).unwrap();
        let before = editing.world.map().unwrap().vertex_height(tile.0, tile.1).unwrap();
        for event in &drag {
            super::handle(event, &mut editing, &mut brush, (&camera, &words, "x.scn"));
        }
        let after = editing.world.map().unwrap().vertex_height(tile.0, tile.1).unwrap();
        if tab == Tab::Terrain {
            assert_eq!(editing.world.map_chunk(), &map[..], "nothing on the terrain tab");
        } else {
            assert!(after > before, "{after} above {before}");
        }
    }
    assert!(editing.step_back(), "one edit");
    assert_eq!(editing.world.map_chunk(), &map[..], "taken back whole");
}

/// With the user's data, a small lasso around a unit's drawn body chooses it, high ground or
/// low, one in the frame's corner does not, and Shift adds to the selection
/// (`CollectUnitsOfClassInFrustum_0050f45a`).
#[test]
fn a_lasso_holds_the_models_it_is_drawn_around() {
    let Some((mut editing, copy)) = waterloo("lasso") else { return };
    std::fs::remove_file(&copy).unwrap();
    let words = super::Words::load(&root(), editing.world.colours.len());
    let mut brush = super::Brush::new(&editing, &words);
    brush.tab = Tab::Units;
    let size = crate::display::frame();
    let mut held = 0;
    for at in (0..editing.ids.len()).step_by(97).take(12) {
        let (id, unit) = (editing.ids[at], editing.placed[at]);
        let camera = view::scene::Camera::perspective((unit.x, unit.y), 0.0, 1.0);
        let body = editing.with_world(|w| w.model_sphere(id)).unwrap();
        let Some((body, _)) = body else { continue };
        let Some(pixel) = camera.projector(size.0, size.1).project(body) else { continue };
        #[allow(clippy::cast_possible_truncation, reason = "a pixel")]
        let (x, y) = (pixel.0 as i32, pixel.1 as i32);
        brush.shift = false;
        editing.lasso(&mut brush, &camera, ((x + 40, y - 40), (x - 40, y + 40)));
        if !brush.selection.contains(id) {
            continue;
        }
        held += 1;
        let count = brush.selection.ids().len();
        brush.shift = true;
        editing.lasso(&mut brush, &camera, ((0, 0), (2, 2)));
        assert!(brush.selection.contains(id), "Shift keeps the chosen");
        assert!(brush.selection.ids().len() >= count, "and only adds");
        brush.shift = false;
        editing.lasso(&mut brush, &camera, ((0, 0), (2, 2)));
        assert!(!brush.selection.contains(id), "not in the corner's");
    }
    assert!(held > 0, "a lasso found the unit it was drawn around");
}

/// With the user's data, a trigger's name is in the scenario at each key (0056cfd5), all its keys
/// one step of the history, and a player combo box lists only the scenario's players.
#[test]
fn a_name_is_kept_at_each_key() {
    use super::trigger_form::{Press, Text};
    use super::triggers::{Lists, Pool};
    let Some((mut editing, _copy)) = waterloo("name-keys") else { return };
    let words = super::Words::load(&root(), editing.world.colours.len());
    let mut brush = super::Brush::new(&editing, &words);
    brush.tab = Tab::Triggers;
    let tech = TechLists::default();
    editing.press_trigger(Press::New, &mut brush.trigger, &tech);
    let before = editing.undo.len();
    let name = |editing: &Editing, brush: &super::Brush| {
        let lists = Lists::read(editing.triggers.as_ref().unwrap()).unwrap();
        lists.name(Pool::Trigger, brush.trigger.picked[0])
    };
    let old = name(&editing, &brush);
    editing.press_trigger(Press::Type(Text::Name), &mut brush.trigger, &tech);
    for c in ['a', 'b', 'c'] {
        super::type_text(&platform::Event::Text(c), &mut editing, &mut brush);
        assert!(name(&editing, &brush).ends_with(c), "shown at once");
    }
    super::type_text(&platform::Event::KeyDown(platform::KEY_BACKSPACE), &mut editing, &mut brush);
    assert_eq!(name(&editing, &brush), format!("{old}ab"));
    assert_eq!(editing.undo.len(), before + 1, "one step");
    assert!(brush.trigger.typing.is_some(), "still typing");
    assert!(editing.step_back());
    assert_eq!(name(&editing, &brush), old, "undone whole");
}

/// With the user's data, leaving the Units tab (`EESEUnit::OnHide_0058bd25`) clears the
/// selection and ends a placement, and the map's view widens from x 225 back to the screen's
/// left (`map_view`).
#[test]
fn leaving_the_units_tab_clears_the_selection() {
    let Some((mut editing, copy)) = waterloo("on-hide") else { return };
    std::fs::remove_file(&copy).unwrap();
    let words = super::Words::load(&root(), editing.world.colours.len());
    let mut brush = super::Brush::new(&editing, &words);
    super::show_tab(Tab::Units, &mut editing, &mut brush);
    let id = editing.ids[0];
    brush.selection.click(super::selection::Click::Select, Some((id, false)));
    brush.placing = Some(1);
    let size = (800, 600);
    assert_ne!(editing.reframe(&brush, size), super::map_view::View::of(Tab::Map, size));
    super::show_tab(Tab::Triggers, &mut editing, &mut brush);
    assert!(brush.selection.ids().is_empty(), "the selection cleared");
    assert!(brush.placing.is_none(), "the placement ended");
    brush.tab = Tab::Map;
    assert_eq!(editing.reframe(&brush, size), super::map_view::View::of(Tab::Map, size));
}

/// A camera object chosen in the Selected Units list shows its own view (00401e3f): the camera
/// stands on it, looking along the way it is turned, at the nearest zoom in the isometric mode,
/// and keeps that turn over another point until it is turned home; any other unit has no view.
#[test]
fn a_camera_object_shows_its_own_view() {
    let Some((mut editing, copy)) = waterloo("camera-object") else { return };
    std::fs::remove_file(&copy).unwrap();
    let mut objects = Vec::new();
    let mut other = None;
    scenario::players::read(&editing.players, &mut |_| {}, &mut |unit| {
        match crate::triggers::camera_placement(&unit) {
            Some(placement) => objects.push((unit.unit_id, placement)),
            None => other = other.or(Some(unit.unit_id)),
        }
    })
    .unwrap();
    let (id, placement) = *objects.first().expect("a camera object at Waterloo");
    assert!(editing.camera_view(other.expect("a soldier")).is_none(), "no view of its own");
    let view = editing.camera_view(id).expect("its view");
    assert_eq!((view.yaw, view.pitch, view.offset), (placement.yaw, placement.pitch, 0.0));
    let mut camera = view::scene::Camera::editor((8.0, 8.0), 0.0);
    super::look_at((&mut camera, &mut editing), Some(super::CameraTo::View(view)));
    assert_eq!((camera.yaw, camera.pitch, camera.distance), (view.yaw, view.pitch, 0.0));
    assert_eq!((camera.target.0, camera.target.1), (view.focus[0], view.focus[1]));
    assert_eq!(camera.lens, view::scene::Lens::Perspective { zoom: 0.0 }, "the nearest");
    super::look_at((&mut camera, &mut editing), Some(super::CameraTo::Point((9.0, 7.0))));
    assert_eq!((camera.target.0, camera.target.1), (9.0, 7.0), "over the point");
    assert_eq!((camera.yaw, camera.pitch), (view.yaw, view.pitch), "the turn kept");
    assert!(crate::editor_camera::return_to_home(&mut camera, true), "and turned home");
    assert_eq!(camera.yaw, crate::editor_camera::HOME_YAW);
}

/// A unit another holds has its place at its outermost holder, which the editor draws where it
/// draws none of what is aboard: what the trigger screen's list centres the camera on
/// (00401fa1). Looks through the campaigns' scenarios for one with passengers.
#[test]
fn a_held_units_place_is_its_holders() {
    let mut files: Vec<PathBuf> = std::fs::read_dir(root().join("game/campaigns"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|c| std::fs::read_dir(c.path().join("scenarios")).ok())
        .flat_map(|folder| folder.flatten().map(|f| f.path()))
        .filter(|path| path.extension().is_some_and(|e| e == "scn"))
        .collect();
    files.sort();
    let held = |path: &PathBuf| {
        let bytes = std::fs::read(path).unwrap();
        let chunk = super::chunk_body(&bytes, scenario::ChunkKind::Players).ok()?;
        let mut found = None;
        scenario::players::read(&chunk, &mut |_| {}, &mut |u| {
            if u.complex && scenario::players::Links::names(u.links.holder) && u.links.holder != 0 {
                found = found.or(Some((u.unit_id, u.links.holder)));
            }
        })
        .ok()?;
        found.map(|(unit, holder)| (path.clone(), unit, holder))
    };
    let Some((path, unit, holder)) = files.iter().find_map(held) else {
        assert!(files.is_empty(), "passengers in a campaign");
        return;
    };
    let name = path.to_str().unwrap();
    let world = crate::scene::World::load(&root(), name).unwrap();
    let units = crate::scene::Units::from_path(&root(), name).unwrap();
    let editing = Editing::open(world, &units, (&root(), name)).unwrap();
    assert_eq!(editing.holder(unit), holder, "{name}");
    assert_eq!(editing.holder(holder), holder, "itself");
    assert!(editing.drawn(holder).is_some(), "its holder is drawn");
}
