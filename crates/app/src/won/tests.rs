//! The lobby's scripts from the user's install (git-ignored), when present: the master script
//! runs without a problem the port does not know, the LAN screen and the game room are laid
//! out as their scripts say, and captures of both are written under `game/compare/` for eyes.

use super::build::{Build, Files, FontSpec, Measure};
use super::draw::{Art, Canvas, Painter};
use super::tree::Rect;
use super::{FolderFiles, resource_folder};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn here() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Measures text as eight pixels a character and images as 10 by 10, for layout tests that
/// must not depend on the system's fonts.
struct Fixed;

impl Measure for Fixed {
    fn width(&self, _: &FontSpec, text: &str) -> i32 {
        8 * i32::try_from(text.chars().count()).unwrap_or(0)
    }
    fn height(&self, font: &FontSpec) -> i32 {
        font.pixels() + 3
    }
    fn image_size(&self, _: &str) -> Option<(i32, i32)> {
        Some((100, 20))
    }
}

/// The room's messages, kept.
struct Collect(Vec<Vec<u8>>);

impl lockstep::original_room::Sink for Collect {
    fn send(&mut self, _: lockstep::original_room::To, body: &[u8]) {
        self.0.push(body.to_vec());
    }
    fn event(&mut self, _: lockstep::original_room::Event) {}
}

struct Memory(BTreeMap<String, String>);

impl Files for Memory {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.0.get(&path.to_ascii_lowercase()).map(|s| s.as_bytes().to_vec())
    }
}

#[test]
fn a_small_screen_builds_and_lays_out() {
    // A container with a label sized by its text, a button laid against the container's
    // bottom right, a group run with a define, an `IfDefined` with its `else`, and a resource
    // string looked up through `SetResource`.
    let script = "Resource Screen { String: Title \"Hello\" }\n\
        GroupDefine Bold { Font: @BoldFont }\n\
        Container Screen {\n\
          SetResource: Screen\n\
          Define: Name First\n\
          Label Title : Bold { Text: @Title }\n\
          WONButton Go { Text: \"$Name$\"; SizeAtLeast: 100,30 }\n\
          IfDefined Name : First { Label Yes { Text: \"y\" } } else { Label No { Text: \"n\" } }\n\
          Size: 400,300\n\
          Layout: Go, SameRight SameBottom, this, -10, -5\n\
          Layout: Title, SameLeft Below, this, 5\n\
          Add: Title, Go\n\
        }\n";
    let files = Memory(BTreeMap::from([("main.cfg".to_owned(), script.to_owned())]));
    let mut build = Build::new(&files, &Fixed);
    build.run_file("main.cfg").unwrap();
    let screen = build.tree.child(build.root, "Screen").unwrap();
    let title = build.tree.child(screen, "Title").unwrap();
    let go = build.tree.child(screen, "Go").unwrap();
    assert_eq!(build.tree.node(title).props.text, "Hello");
    assert_eq!(build.tree.node(title).rect.width, 40);
    assert_eq!(build.tree.node(go).props.text, "First");
    assert_eq!(build.tree.node(go).rect, Rect { x: 290, y: 265, width: 100, height: 30 });
    assert!(build.tree.child(screen, "Yes").is_some());
    assert!(build.tree.child(screen, "No").is_none());
    assert!(build.notes.is_empty(), "{:?}", build.notes);
}

fn build_master<'a>(files: &'a dyn Files, art: &'a dyn Measure) -> Option<Build<'a>> {
    let mut build = Build::new(files, art);
    build.run_file("_LobbyMaster.cfg").ok()?;
    Some(build)
}

fn capture(build: &Build<'_>, art: &Art<'_>, screen: u32, path: &Path) {
    capture_with(build, art, screen, &super::input::Input::default(), path);
}

fn capture_with(
    build: &Build<'_>,
    art: &Art<'_>,
    screen: u32,
    input: &super::input::Input,
    path: &Path,
) {
    let rect = build.tree.node(screen).rect;
    let mut canvas = Canvas::new(rect.width, rect.height);
    let table = crate::skirmish::colour_table(&here()).unwrap_or_default();
    let colours = super::room::player_colours(&table);
    let painter = Painter { build, art, states: input.states(), colours };
    let clip = Rect { x: 0, y: 0, width: rect.width, height: rect.height };
    painter.draw(&mut canvas, screen, (-rect.x, -rect.y), clip);
    painter.overlay(&mut canvas, input, clip);
    let mut pixels: Vec<[u8; 3]> =
        canvas.pixels.iter().map(|p| p.to_be_bytes()).map(|[_, r, g, b]| [r, g, b]).collect();
    let (width, height) = (rect.width as u32, rect.height as u32);
    let image = view::Image { width, height, pixels: &mut pixels };
    let mut out = vec![0u8; view::bmp_bytes(width, height) as usize];
    view::write_bmp(&image, &mut out);
    // On a build machine the capture is printed, for the person to keep (`WON_PRINT_CAPTURE`).
    if std::env::var_os("WON_PRINT_CAPTURE").is_some() {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("capture.bmp");
        // In numbered lines, which the build machine's other output cannot split.
        let text = base64(&out);
        for (index, chunk) in text.as_bytes().chunks(4096).enumerate() {
            eprintln!("CAPTURE {name} {index} {}", String::from_utf8_lossy(chunk));
        }
        return;
    }
    let _ = std::fs::create_dir_all(path.parent().unwrap());
    std::fs::write(path, out).unwrap();
}

pub(super) fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let word =
            chunk.iter().enumerate().fold(0u32, |w, (i, &b)| w | u32::from(b) << (16 - 8 * i));
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            let digit = DIGITS[((word >> shift) & 63) as usize];
            text.push(if i <= chunk.len() { char::from(digit) } else { '=' });
        }
    }
    text
}

#[test]
fn the_lan_screen_and_room_build_from_the_users_scripts() {
    let Some(folder) = resource_folder(&here()) else {
        eprintln!("no WONLobby Resources; skipping");
        return;
    };
    let files = FolderFiles { root: folder };
    let art = Art::new(&files);
    let mut build = build_master(&files, &art).expect("the master script runs");
    eprintln!("notes: {:#?}", build.notes);
    let lan = build.tree.child(build.root, "LanScreen").expect("the LAN screen");
    let rect = Rect { x: 0, y: 0, width: 800, height: 600 };
    build.tree.resize(lan, rect);
    build.tree.settle();
    for name in [
        "TabCtrl",
        "LowerLayoutPoint",
        "LowerDivider",
        "LowerBannerFrame",
        "TopFrame",
        "GameLogo",
        "BackButton",
    ] {
        let id = build.tree.child(lan, name);
        eprintln!("{name}: {:?}", id.map(|i| build.tree.node(i).rect));
    }
    let tabs = build.tree.child(lan, "TabCtrl").expect("its tabs");
    let tab_rect = build.tree.node(tabs).rect;
    assert!(tab_rect.width > 700, "{tab_rect:?}");
    assert!(tab_rect.height > 300, "{tab_rect:?}");
    let out = here().join("game/compare/ui-screens");
    capture(&build, &art, lan, &out.join("port-lan-games.bmp"));
    // The game room's tab.
    build.tree.node_mut(tabs).props.current_tab = 2;
    let room = build.tree.child(lan, "GameTab").expect("the room");
    for path in [
        "TopChat",
        "GameChat",
        "GameChat.InputFrame",
        "GameChat.ChatBox",
        "LeftRightSplit",
        "GameUserList",
        "BottomTabCtrl",
        "GameOptions",
        "GameOptions.PlayerOptions",
        "GameOptions.MapSizeCombo",
    ] {
        let id = build.tree.find(room, path);
        eprintln!("{path}: {:?}", id.map(|i| build.tree.node(i).rect));
    }
    // The room as its host sees it alone, with a computer in the second seat.
    let options = build.tree.find(room, "GameOptions").expect("the options");
    let maps = vec!["Continental".to_owned(), "Highlands".to_owned()];
    let mut panel = super::room::RoomPanel::bind(&mut build.tree, options, &maps);
    panel.active = true;
    let mut state = lockstep::original_room::Room::new(true, 2);
    state.seat_host(1);
    panel.update_all(&mut build.tree, &state);
    let mut person = super::room::Person::default();
    person.names[0] = "Host".to_owned();
    panel.update_players(&mut build.tree, &state, &person);
    build.tree.settle();
    assert!(panel.options.iter().all(Option::is_some), "every option's control");
    assert!(panel.rows.iter().flatten().all(Option::is_some), "every row's control");
    capture(&build, &art, lan, &out.join("port-lan-room.bmp"));
    // The host clicks its colour button: the chooser opens under it without its own colour.
    let button = panel.rows[0][2].expect("the first row's colour button");
    let place = super::input::screen_rect(&build.tree, lan, button);
    let centre = (place.x + place.width / 2, place.y + place.height / 2);
    let mut input = super::input::Input::default();
    input.pressed(&build.tree, lan, centre);
    assert_eq!(input.released(&mut build.tree, lan, centre), None);
    panel.chooser_opened(&mut input, &state);
    let chooser = input.chooser.expect("the chooser open");
    assert!(chooser.taken[0], "the host's own colour is not offered");
    let pick = (chooser.rect.x + 8 + 28 * 2, chooser.rect.y + 8);
    input.moved(&build.tree, lan, pick);
    capture_with(&build, &art, lan, &input, &out.join("port-lan-room-chooser.bmp"));
    let action = input.released(&mut build.tree, lan, pick).expect("colour 2 picked");
    let mut sink = Collect(Vec::new());
    panel.act(&mut build.tree, &mut state, &action, &mut sink);
    assert_eq!(sink.0, vec![vec![0x65, 0, 2, 2]], "the host's colour goes to everyone");
}
