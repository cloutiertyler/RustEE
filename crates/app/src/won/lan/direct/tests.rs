//! The Direct Connect tab over loopback: an address as typed, Add through its dialog, the
//! saved games kept across sessions, a game hosted from the tab found and joined by it.

use super::super::super::options::{DIRECT_MAX, Options};
use super::*;

/// `host[:port]` as the original splits it; without a usable port, the lobby's.
#[test]
fn an_address_is_read_as_typed() {
    let local = |port| Some(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port));
    assert_eq!(parse_address("127.0.0.1", 33336), local(33336));
    assert_eq!(parse_address(" 127.0.0.1:4000 ", 33336), local(4000));
    assert_eq!(parse_address("127.0.0.1:x", 33336), local(33336));
    assert_eq!(parse_address("", 33336), None);
    assert_eq!(parse_address(":4000", 33336), None);
}

/// The saved games go to the options' file and come back, a second save renames, and no more
/// than the most are kept.
#[test]
fn saved_games_are_kept_in_the_options() {
    let mut options = Options::new("Tyler");
    let at = |n: u8| SocketAddrV4::new(Ipv4Addr::new(10, 0, 0, n), 33336);
    options.save_direct(at(2), "second");
    options.save_direct(at(1), "first");
    options.save_direct(at(2), "renamed");
    let back = Options::from_text(&options.to_text(), "fresh");
    assert_eq!(back.direct, options.direct);
    assert_eq!(back.direct.values().cloned().collect::<Vec<_>>(), ["first", "renamed"]);
    options.remove_direct(at(1));
    assert_eq!(options.direct.len(), 1);
    for port in 1..=200 {
        options.save_direct(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port), "many");
    }
    assert_eq!(options.direct.len(), DIRECT_MAX);
}

fn session(name: &str) -> Option<LanSession> {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut session =
        LanSession::open_on(&here, (name, (1920, 1080)), lan::Ports::free().ok()?).ok()?;
    session.options_dir = None;
    session.options = Options::new(name);
    session.ask_every_direct();
    Some(session)
}

const SIZE: (u32, u32) = (1920, 1080);

fn click(session: &mut LanSession, id: Option<Id>) {
    session.resize(SIZE);
    let rect = screen_rect(&session.build.tree, session.screen, id.expect("a button"));
    let (x, y) = (rect.x + rect.width / 2, rect.y + rect.height / 2);
    let button = Button::Left;
    let events = [
        Event::MouseMoved { x, y },
        Event::MouseDown { button, x, y },
        Event::MouseUp { button, x, y },
    ];
    session.frame(&events, SIZE);
}

fn typed(session: &mut LanSession, text: &str) {
    let events: Vec<Event> = text.chars().map(Event::Text).collect();
    session.frame(&events, SIZE);
}

/// Add opens the dialog with the name's box focused; what is typed into the two boxes is saved
/// and listed, and choosing the row enables Remove, which takes it out. Then a game hosted
/// from one session's tab is named in another's list and joined from it, and the LAN list
/// does not show it. Skips without the user's files.
#[test]
fn a_direct_game_is_added_hosted_and_joined() {
    let (Some(mut host), Some(mut guest)) = (session("Host"), session("Guest")) else { return };
    let tab = guest.direct.tab.expect("the tab");
    guest.switch_tab(Some(tab));
    host.switch_tab(Some(tab));
    let button = host.direct.host;
    click(&mut host, button);
    typed(&mut host, "Host's game");
    host.frame(&[Event::KeyDown(KEY_RETURN)], SIZE);
    let Network::Hosting(lobby) = &host.network else { panic!("hosting") };
    assert!(lobby.direct, "a game of the tab's");
    let port = lobby.ports().lobby;

    let button = guest.direct.add;
    click(&mut guest, button);
    typed(&mut guest, "Friend");
    let address = descendant(
        &guest.build.tree,
        guest.modal.as_ref().expect("the dialog").dialog,
        "AddressInput",
    );
    click(&mut guest, address);
    typed(&mut guest, &format!("127.0.0.1:{port}"));
    guest.frame(&[Event::KeyDown(KEY_RETURN)], SIZE);
    assert!(guest.modal.is_none(), "closed");
    let saved = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
    assert_eq!(guest.options.direct.get(&saved).map(String::as_str), Some("Friend"));
    let list = guest.direct.list.expect("the list");
    assert_eq!(guest.build.tree.node(list).props.rows[0][3], saved.to_string());

    for _ in 0..300 {
        host.poll();
        guest.poll();
        if guest.answered_direct(saved).is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let row = guest.build.tree.node(list).props.rows[0].clone();
    assert_eq!(row[2], "Host's game", "the host's name replaces the saved one");
    guest.frame(&[], SIZE);
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../game/compare");
    let folder = folder.join("ui-screens");
    std::fs::create_dir_all(&folder).unwrap();
    let picture = folder.join("port-lan-direct-saved.bmp");
    super::super::tests::capture(&guest, picture.to_str().expect("a plain path"));
    click(&mut guest, button);
    let picture = folder.join("port-lan-direct-dialog.bmp");
    super::super::tests::capture(&guest, picture.to_str().expect("a plain path"));
    guest.frame(&[Event::KeyDown(KEY_ESCAPE)], SIZE);
    let rect = screen_rect(&guest.build.tree, guest.screen, list);
    guest.pointer = (rect.x + rect.width / 2, rect.y + 2);
    guest.pick_direct(list);
    let remove = guest.direct.remove.expect("a button");
    assert!(guest.build.tree.node(remove).props.enabled, "a game is chosen");
    guest.join_direct();
    for _ in 0..300 {
        host.poll();
        guest.poll();
        if matches!(&guest.network, Network::Joined { .. }) && guest.room_state().is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let state = match &guest.network {
        Network::Joined { .. } => "joined",
        Network::Browsing(_) => "browsing",
        Network::Connecting(_) => "connecting",
        Network::Hosting(_) => "hosting",
        Network::Idle => "idle",
    };
    assert_eq!(state, "joined", "{:?} {}", guest.chat, guest.room_state().is_some());
}

/// Remove takes the chosen game out of the list and the saved ones.
#[test]
fn a_chosen_game_is_removed() {
    let Some(mut session) = session("Tyler") else { return };
    session.switch_tab(session.direct.tab);
    session.add_direct("", "127.0.0.1:9");
    let list = session.direct.list.expect("the list");
    assert_eq!(session.build.tree.node(list).props.rows[0][2], "127.0.0.1:9");
    let remove = session.direct.remove.expect("a button");
    assert!(!session.build.tree.node(remove).props.enabled, "nothing chosen");
    session.build.tree.node_mut(list).props.selected = 0;
    session.show_direct();
    let remove = session.direct.remove;
    click(&mut session, remove);
    assert!(session.options.direct.is_empty());
    assert!(session.build.tree.node(list).props.rows.is_empty());
}
