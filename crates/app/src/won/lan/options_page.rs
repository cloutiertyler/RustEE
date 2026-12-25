//! The LAN screen's Options tab in play (`notes/neoee_host.md` 9, "The Options page"): the
//! controls of `LobbyOptionsCtrl` (vtable 0083d4a4, `HandleComponentEvent` 007a9c50, refresh
//! 007aa0c0 and 007a9f50) bound to what the lobby remembers ([`Options`]). A check box sets
//! its field as it is clicked, the Max Ping Query and Default Tab combos choose a value, the
//! Username combo uses the name chosen, Add opens the name dialog, Remove drops the name in
//! use, and Restore Defaults puts the page back as the constructor leaves it; each change is
//! saved. The lobby's own behaviour then follows the fields: its click sounds are the lobby
//! sound effects' (`+0x5c`), the room's arrivals the staging ones' (`+0x5f`), and the screen
//! opens on the default tab.

use super::*;
use crate::won::options::{FLAGS, Flag};

/// The largest port below the range the dialog takes (`007e3b10`: over 0x1387).
const PORT_LOW_LAST: u16 = 0x1387;

/// The page's components that are not check boxes, found by name once.
#[derive(Clone, Debug, Default)]
pub(super) struct OptionParts {
    ping: Option<Id>,
    tab: Option<Id>,
    name: Option<Id>,
    add: Option<Id>,
    remove: Option<Id>,
    restore: Option<Id>,
    /// `ResetFiltersButton` (id 8 in `LobbyOptionsCtrl`'s constructor).
    reset: Option<Id>,
    /// `LANBroadcastChangeButton` (`ChangeLANBroadcast`, 0x30d54).
    change: Option<Id>,
    checks: Vec<(Id, Flag)>,
}

/// The default tab combo's entries, in the order `LanOptions.cfg`'s `TextItem:` lists them
/// (`@Lan, @DirectConnect, @Options, @Help`), by the page each opens.
const TAB_PAGES: [&str; 4] = ["LanTab", "DirectConnectTab", "OptionsTab", "HelpTab"];

/// The seconds since 1970, which the names' last use is kept in.
fn seconds() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A new "Unknown" name, as the original makes one for a person whose list of names is empty
/// (007477e0: "Unknown" and a number below 10,000 hashed from the clock; here the clock's own
/// last four digits **[port]**).
pub(super) fn fresh_name() -> String {
    let name = format!("{}{}", crate::registry_options::UNKNOWN, seconds() % 10_000);
    assert!(name.len() > crate::registry_options::UNKNOWN.len(), "told from another unnamed one");
    assert!(name.len() <= crate::registry_options::UNKNOWN.len() + 4, "four digits at most");
    name
}

impl LanSession {
    /// Finds the page's components, on the Options page alone: the Direct Connect page before
    /// it has an `AddButton` too (`DirectConnectCtrl.cfg`), which a search of the whole screen
    /// finds first.
    pub(super) fn find_option_parts(&mut self) {
        let tree = &self.build.tree;
        let page = descendant(tree, self.screen, "OptionsTab").unwrap_or(self.screen);
        let find = |name: &str| descendant(tree, page, name);
        let checks =
            FLAGS.iter().filter_map(|flag| find(flag.control()).map(|id| (id, *flag))).collect();
        self.option_parts = OptionParts {
            ping: find("ConnectionSpeedCombo"),
            tab: find("TabSelectCombo"),
            name: find("UserNameCombo"),
            add: find("AddButton"),
            remove: find("RemoveLanNameButton"),
            restore: find("RestoreDefaultsButton"),
            reset: find("ResetFiltersButton"),
            change: find("LANBroadcastChangeButton"),
            checks,
        };
    }

    /// Puts what the lobby remembers into the page's controls (007aa0c0: each check from its
    /// getter, the ping combo at the entry for the limit, the default tab combo at its text,
    /// the name combo with the names and the one in use).
    pub(super) fn show_options(&mut self) {
        let parts = self.option_parts.clone();
        for (id, flag) in &parts.checks {
            self.build.tree.node_mut(*id).props.checked = self.options.flag(*flag);
        }
        if let Some(combo) = parts.ping {
            self.build.tree.node_mut(combo).props.selected =
                i32::try_from(self.options.ping_index()).unwrap_or(0);
        }
        if let Some(combo) = parts.tab {
            let props = &mut self.build.tree.node_mut(combo).props;
            let at =
                props.items.iter().position(|i| i.eq_ignore_ascii_case(&self.options.default_tab));
            props.selected = at.and_then(|a| i32::try_from(a).ok()).unwrap_or(0);
        }
        if let Some(combo) = parts.name {
            let names: Vec<String> = self.options.names.iter().map(|n| n.0.clone()).collect();
            let at = names.iter().position(|n| *n == self.options.name);
            let props = &mut self.build.tree.node_mut(combo).props;
            props.items = if names.is_empty() { vec![self.options.name.clone()] } else { names };
            props.selected = at.and_then(|a| i32::try_from(a).ok()).unwrap_or(0);
        }
        // Remove waits for a name that is in the list.
        let listed = self.options.names.iter().any(|n| n.0 == self.options.name);
        if let Some(remove) = parts.remove {
            self.build.tree.node_mut(remove).props.enabled = listed;
        }
        assert!(self.build.tree.nodes.len() > 1, "a page to show");
    }

    /// The page's own actions; whether it took `action`.
    pub(super) fn options_action(&mut self, action: &Action) -> bool {
        let parts = self.option_parts.clone();
        let handled = match *action {
            Action::Toggled { id, checked } => {
                let flag = parts.checks.iter().find(|c| c.0 == id).map(|c| c.1);
                flag.inspect(|flag| self.options.set_flag(*flag, checked)).is_some()
            }
            Action::Selected { combo, entry } if Some(combo) == parts.ping => {
                self.options.set_ping_index(usize::try_from(entry).unwrap_or(0));
                true
            }
            Action::Selected { combo, entry } if Some(combo) == parts.tab => {
                let text = self
                    .build
                    .tree
                    .node(combo)
                    .props
                    .items
                    .get(usize::try_from(entry).unwrap_or(0))
                    .cloned();
                self.options.set_default_tab(&text.unwrap_or_default());
                true
            }
            Action::Selected { combo, entry } if Some(combo) == parts.name => {
                let text = self
                    .options
                    .names
                    .get(usize::try_from(entry).unwrap_or(0))
                    .map(|n| n.0.clone());
                if let Some(name) = text {
                    self.use_name(&name);
                }
                true
            }
            Action::Clicked(id) if Some(id) == parts.restore => {
                let port = self.options.broadcast_port;
                self.options.restore_defaults();
                if self.options.broadcast_port != port {
                    self.apply_broadcast_port();
                }
                true
            }
            // Reset Filters (case 8 of 007a9c50): 007491c0 empties the lobby's saved list
            // filters, then the lists are told to refill (message 0x186c2). The port keeps
            // no filters, so only the refill is left, which every handled click does below.
            Action::Clicked(id) if Some(id) == parts.reset => true,
            Action::Clicked(id) if Some(id) == parts.change => {
                self.open_port_dialog();
                true
            }
            Action::Clicked(id) if Some(id) == parts.remove => {
                let fresh = fresh_name();
                self.options.remove_name(&fresh);
                self.name.clone_from(&self.options.name);
                true
            }
            Action::Clicked(id) if Some(id) == parts.add => {
                self.open_name_dialog();
                true
            }
            _ => false,
        };
        if handled {
            // Show Games in Progress and Reset Filters send the lists a refill (0x186db,
            // 0x186c2): the list shows what the setting lets through.
            self.refill_games();
            self.show_options();
            if let Some(here) = self.options_dir.clone() {
                self.options.save(&here);
            }
        }
        handled
    }

    /// The broadcast port the person may use: 5000 to 65535 (`007e3b10` accepts a value over
    /// 0x1387 and under 0x10000) and not the game's own port (`GamePortLabel`, the lobby's).
    pub(super) fn good_port(&self, text: &str) -> Option<u16> {
        // `007e3b10` reads the box's text as a number (713320); nothing numeric is 0.
        let value: u32 = text.trim().parse().unwrap_or(0);
        let port = u16::try_from(value).ok().filter(|p| *p > PORT_LOW_LAST)?;
        let good = port != self.ports.lobby;
        assert!(!good || port > PORT_LOW_LAST, "in range");
        good.then_some(port)
    }

    /// Whether the open port dialog's box holds a port OK may take.
    pub(super) fn port_is_good(&self) -> bool {
        let text =
            self.modal.as_ref().and_then(|m| descendant(&self.build.tree, m.dialog, "PortInput"));
        text.is_some_and(|i| self.good_port(&self.build.tree.node(i).props.text).is_some())
    }

    /// OK waits for a good port (`007e3b10`, run as the box changes and as the dialog opens).
    pub(super) fn check_port(&mut self) {
        let good = self.port_is_good();
        let ok =
            self.modal.as_ref().and_then(|m| descendant(&self.build.tree, m.dialog, "OKButton"));
        if let Some(ok) = ok {
            self.build.tree.node_mut(ok).props.enabled = good;
        }
    }

    /// Change: the "Specify Port..." dialog opens with the current port in its box and the
    /// game's port in its instructions (`007cd9d0`: `7e3920` fills the box, `7e3a10` the
    /// label from the lobby's port, `7e3900` focuses the box and validates).
    fn open_port_dialog(&mut self) {
        let texts = Texts {
            title: dialogs::scoped(&self.build, "LANPortDialog", "Title"),
            body: self.ports.lobby.to_string(),
            ..Texts::default()
        };
        self.show_modal(Kind::LanPort, Purpose::SetPort, &texts);
        let input =
            self.modal.as_ref().and_then(|m| descendant(&self.build.tree, m.dialog, "PortInput"));
        if let Some(input) = input {
            self.build.tree.node_mut(input).props.text = self.options.broadcast_port.to_string();
        }
        self.modal_input.focus = input;
        self.check_port();
    }

    /// The dialog's OK with a different port (`007cd9d0`): the lobby keeps it (`7496b0`), the
    /// screen refills (`7d0660`) and the browser asks on it.
    pub(super) fn set_broadcast_port(&mut self, port: u16) {
        assert!(port > PORT_LOW_LAST, "a good port");
        if port != self.options.broadcast_port {
            self.options.broadcast_port = port;
            self.options.changed = true;
            self.apply_broadcast_port();
            if let Some(here) = self.options_dir.clone() {
                self.options.save(&here);
            }
        }
        assert_eq!(self.options.broadcast_port, port, "kept");
    }

    /// The options' port is the one the label shows and the browser asks on.
    fn apply_broadcast_port(&mut self) {
        let port = self.options.broadcast_port;
        self.ports.broadcast = port;
        self.show_broadcast_port();
        if matches!(self.network, Network::Browsing(_)) {
            self.network = match browser_on(port) {
                Ok(browser) => Network::Browsing(Box::new(browser)),
                Err(_) => Network::Idle,
            };
        }
    }

    /// Fills the game list again as the setting lets games in progress through, by the header's
    /// filters and order as any refill (007b2370, through 007b22d0).
    fn refill_games(&mut self) {
        if let Network::Browsing(browser) = &self.network {
            // A game in progress shows only with Show Games in Progress (`+0x62`).
            let show = self.options.flag(Flag::GamesInProgress);
            self.heard = browser.listed().into_iter().filter(|g| show || !g.in_progress).collect();
            self.arrange();
        }
        assert!(self.listed.len() <= self.heard.len(), "only games heard of");
    }

    /// Uses `name` from now on: the room's person and the list's order follow.
    pub(super) fn use_name(&mut self, name: &str) {
        let now = seconds();
        self.options.use_name(name, now);
        self.name.clone_from(&self.options.name);
        assert!(!self.name.is_empty(), "a name to play under");
    }

    /// Add: the name dialog opens over the screen (`LANNameDialog`, title "Enter Name..."), its
    /// box emptied and focused each time (`007e3730`, called by `007cd980`).
    fn open_name_dialog(&mut self) {
        let texts = Texts {
            title: dialogs::scoped(&self.build, "LANNameDialog", "Title"),
            ..Texts::default()
        };
        self.show_modal(Kind::LanName, Purpose::AddName, &texts);
        let input = self
            .modal
            .as_ref()
            .and_then(|m| descendant(&self.build.tree, m.dialog, "LANNameInput"));
        if let Some(input) = input {
            self.build.tree.node_mut(input).props.text.clear();
        }
        self.modal_input.focus = input;
    }

    /// The name dialog's OK: the name is used and listed.
    pub(super) fn add_name(&mut self, text: &str) {
        self.use_name(text.trim());
        self.show_options();
        if let Some(here) = self.options_dir.clone() {
            self.options.save(&here);
        }
    }

    /// The tab the screen opens on: the page the default tab names (`TabSelectCombo`'s text),
    /// else the game list's.
    pub(super) fn default_tab_index(&self) -> Option<usize> {
        let entries = self.option_parts.tab.map(|t| self.build.tree.node(t).props.items.clone())?;
        let entry =
            entries.iter().position(|e| e.eq_ignore_ascii_case(&self.options.default_tab))?;
        let page = TAB_PAGES.get(entry)?;
        let tabs = self.parts.tabs?;
        let list = &self.build.tree.node(tabs).props.tabs;
        list.iter().position(|t| self.build.tree.node(t.1).name.eq_ignore_ascii_case(page))
    }

    /// Whether the lobby's click sounds are on (`LobbySoundEffectsCheck`).
    pub(super) fn click_sounds_on(&self) -> bool {
        self.options.flag(Flag::LobbySounds)
    }

    /// Whether the menus' music plays on in the lobby (`LobbyMusicCheck`, 00749810): its music
    /// object plays by putting the music's volume at the player's own (`EELobbyMusic`, 0068348a)
    /// and stops by putting it at none (006834a5).
    pub fn lobby_music_on(&self) -> bool {
        self.options.flag(Flag::LobbyMusic)
    }

    /// Whether the room's sounds are on (`StagingSoundEffectsCheck`).
    pub(super) fn staging_sounds_on(&self) -> bool {
        self.options.flag(Flag::StagingSounds)
    }

    /// The options the page holds, for a test.
    #[cfg(test)]
    pub(super) fn options(&self) -> &Options {
        &self.options
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::won::options::Options;

    fn session() -> Option<LanSession> {
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut session =
            LanSession::open_on(&here, ("Tyler", (1920, 1080)), lan::Ports::free().ok()?).ok()?;
        // A test never writes the user's file.
        session.options_dir = None;
        session.options = Options::new("Tyler");
        session.show_options();
        Some(session)
    }

    /// Clicking each check box sets its field (the setters 007496d0 to 007498a0 behind the
    /// handler's switch), the ping combo's choice sets the limit, Restore Defaults puts every
    /// control back, and the page shows what the object holds (007aa0c0).
    #[test]
    fn the_page_follows_the_clicks() {
        let Some(mut session) = session() else { return };
        for (id, flag) in session.option_parts.checks.clone() {
            let shown = session.build.tree.node(id).props.checked;
            assert_eq!(shown, session.options().flag(flag), "{flag:?} shown");
            session.options_action(&Action::Toggled { id, checked: !shown });
            assert_eq!(session.options().flag(flag), !shown, "{flag:?} toggled");
        }
        let combo = session.option_parts.ping.expect("the ping combo");
        session.options_action(&Action::Selected { combo, entry: 4 });
        assert_eq!(session.options().ping_limit, 45);
        assert_eq!(session.build.tree.node(combo).props.selected, 4);
        let restore = session.option_parts.restore.expect("Restore Defaults");
        session.options_action(&Action::Clicked(restore));
        assert_eq!(session.options().ping_limit, 25);
        assert_eq!(session.build.tree.node(combo).props.selected, 2);
        for (id, flag) in session.option_parts.checks.clone() {
            assert_eq!(session.build.tree.node(id).props.checked, flag.default_value());
        }
    }

    /// Add opens the name dialog with its box focused, typing and OK use the name and list it
    /// as the combo's one, and Remove drops it and the page falls back to a fresh one.
    #[test]
    fn a_name_is_added_and_removed() {
        let Some(mut session) = session() else { return };
        let add = session.option_parts.add.expect("Add");
        session.options_action(&Action::Clicked(add));
        let modal = session.modal.clone().expect("the name dialog");
        assert_eq!(modal.kind, Kind::LanName);
        for c in "Ann".chars() {
            session.event(&Event::Text(c));
        }
        session.event(&Event::KeyDown(KEY_RETURN));
        assert!(session.modal.is_none(), "OK closes it");
        assert_eq!(session.name, "Ann");
        let combo = session.option_parts.name.expect("the name combo");
        assert_eq!(session.build.tree.node(combo).props.items, ["Ann"]);
        let remove = session.option_parts.remove.expect("Remove");
        assert!(session.build.tree.node(remove).props.enabled);
        session.options_action(&Action::Clicked(remove));
        assert!(session.name.starts_with("Unknown"), "{}", session.name);
        assert!(session.options().names.is_empty());
    }

    /// The page's own Add, clicked where it is drawn at each window size, opens the name dialog
    /// (the Direct Connect page's button of the same name is not taken for it); OK clicked uses
    /// and lists the name, the lobby's file gives it back, a second name joins the combo, the
    /// combo chooses between them, and Remove clicked drops the one in use.
    #[test]
    fn add_clicked_on_the_page_opens_the_name_dialog() {
        for size in [(1024, 768), (1920, 1200), (2992, 1870)] {
            let Some(mut session) = session() else { return };
            session.frame(&[], size);
            let options = session.build.tree.child(session.screen, "OptionsTab");
            let tabs = session.parts.tabs.expect("tabs");
            let list = session.build.tree.node(tabs).props.tabs.clone();
            let at = list.iter().position(|t| Some(t.1) == options);
            session.switch_tab(at);
            let click = |session: &mut LanSession, root: Id, corner: (i32, i32), id: Id| {
                let rect = screen_rect(&session.build.tree, root, id);
                let (x, y) =
                    (corner.0 + rect.x + rect.width / 2, corner.1 + rect.y + rect.height / 2);
                let events = [
                    Event::MouseMoved { x, y },
                    Event::MouseDown { button: Button::Left, x, y },
                    Event::MouseUp { button: Button::Left, x, y },
                ];
                session.frame(&events, size);
            };
            let screen = session.screen;
            // Beside the Username combo, whatever the search for the parts found.
            let combo = session.option_parts.name.expect("the name combo");
            let page = session.build.tree.node(combo).parent.expect("its frame");
            let button = |session: &LanSession, name: &str| {
                session.build.tree.child(page, name).expect(name)
            };
            for name in ["Ann", "Bob"] {
                let add = button(&session, "AddButton");
                click(&mut session, screen, (0, 0), add);
                let modal = session.modal.clone().expect("the name dialog");
                assert_eq!(modal.kind, Kind::LanName, "{size:?}");
                let input = descendant(&session.build.tree, modal.dialog, "LANNameInput");
                assert_eq!(session.modal_input.focus, input, "the box has the keys");
                assert_eq!(session.build.tree.node(input.expect("a box")).props.text, "");
                let typed: Vec<Event> = name.chars().map(Event::Text).collect();
                session.frame(&typed, size);
                let ok = descendant(&session.build.tree, modal.dialog, "OkButton").expect("OK");
                click(&mut session, modal.dialog, (modal.rect.x, modal.rect.y), ok);
                assert!(session.modal.is_none(), "OK closes it");
                assert_eq!((session.name.as_str(), session.options().name.as_str()), (name, name));
                let again = Options::from_text(&session.options().to_text(), "Unknown1");
                assert_eq!((again.name.as_str(), &again.names), (name, &session.options().names));
            }
            assert_eq!(session.build.tree.node(combo).props.items, ["Ann", "Bob"]);
            assert_eq!(session.build.tree.node(combo).props.selected, 1);
            session.act(Action::Selected { combo, entry: 0 });
            assert_eq!(session.name, "Ann");
            let remove = button(&session, "RemoveLanNameButton");
            click(&mut session, screen, (0, 0), remove);
            assert_eq!(session.name, "Bob");
            assert_eq!(session.build.tree.node(combo).props.items, ["Bob"]);
        }
    }

    /// The default tab combo names the page the screen opens on, and the sounds follow the
    /// check boxes.
    #[test]
    fn the_default_tab_and_the_sounds_follow_the_options() {
        let Some(mut session) = session() else { return };
        assert_eq!(session.default_tab_index(), session.parts.list_tab);
        let combo = session.option_parts.tab.expect("the default tab combo");
        session.options_action(&Action::Selected { combo, entry: 2 });
        assert_eq!(session.options().default_tab, session.build.tree.node(combo).props.items[2]);
        let options_tab = session.default_tab_index().expect("the Options tab");
        assert_ne!(Some(options_tab), session.parts.list_tab);
        assert!(session.click_sounds_on() && session.staging_sounds_on());
        session.options.set_flag(Flag::LobbySounds, false);
        assert!(!session.click_sounds_on());
        let before = session.lobby_music_on();
        session.options.set_flag(Flag::LobbyMusic, !before);
        assert_eq!(session.lobby_music_on(), !before);
    }

    /// Change opens "Specify Port..." with the port in its box (`007cd9d0`); OK waits for a
    /// number over 4999 and under 65536 that is not the game's port (`007e3b10`), the box holds
    /// five characters, and OK sets the port the lobby keeps and the label shows.
    #[test]
    fn the_port_dialog_takes_only_a_good_port() {
        let Some(mut session) = session() else { return };
        let change = session.option_parts.change.expect("Change");
        session.options_action(&Action::Clicked(change));
        let modal = session.modal.clone().expect("the port dialog");
        assert_eq!((modal.kind, modal.purpose.clone()), (Kind::LanPort, Purpose::SetPort));
        let input = descendant(&session.build.tree, modal.dialog, "PortInput").expect("the box");
        let ok = descendant(&session.build.tree, modal.dialog, "OKButton").expect("OK");
        assert_eq!(session.build.tree.node(input).props.text, "8585");
        assert!(session.build.tree.node(ok).props.enabled, "8585 is a good port");
        let game = session.ports.lobby;
        let free = lan::Ports::free().expect("a free port").broadcast;
        let tries = [
            ("", false),
            ("4999", false),
            ("5000", true),
            ("65536", false),
            (game.to_string().leak(), false),
            ("12ab", false),
            (free.to_string().leak(), true),
        ];
        for (text, good) in tries {
            while !session.build.tree.node(input).props.text.is_empty() {
                session.event(&Event::KeyDown(KEY_BACKSPACE));
            }
            for c in text.chars() {
                session.event(&Event::Text(c));
            }
            assert_eq!(session.build.tree.node(ok).props.enabled, good, "{text:?}");
        }
        // The sixth character is not taken.
        session.event(&Event::Text('1'));
        assert!(session.build.tree.node(input).props.text.len() <= 5);
        session.event(&Event::KeyDown(KEY_RETURN));
        assert!(session.modal.is_none(), "OK closes it");
        assert_eq!(session.options().broadcast_port, free);
        assert_eq!(session.ports.broadcast, free);
        let label = descendant(&session.build.tree, session.screen, "LANBroadcastDetailLabel");
        assert_eq!(session.build.tree.node(label.expect("the label")).props.text, free.to_string());
    }

    /// Reset Filters is the page's own (its click is taken and the lists refill) and Show Games
    /// in Progress decides whether a game under way is listed.
    #[test]
    fn reset_filters_and_games_in_progress_are_taken() {
        let Some(mut session) = session() else { return };
        let reset = session.option_parts.reset.expect("Reset Filters");
        assert!(session.options_action(&Action::Clicked(reset)));
        let check = session
            .option_parts
            .checks
            .iter()
            .find(|c| c.1 == Flag::GamesInProgress)
            .map(|c| c.0)
            .expect("the check");
        assert!(session.options_action(&Action::Toggled { id: check, checked: false }));
        assert!(!session.options().flag(Flag::GamesInProgress));
        assert!(session.listed.is_empty(), "nothing is listed on a quiet network");
    }

    /// The check fills the list from every game heard of, as the browser's news does: the games
    /// heard of are kept with it, so the next frame finds no game listed that was not heard of.
    #[test]
    fn games_in_progress_fills_what_was_heard_too() {
        let Some(mut session) = session() else { return };
        let lobby = SocketAddr::from(([10, 0, 0, 1], 1));
        session.heard = vec![Listed {
            lobby,
            name: "gone".to_owned(),
            counts: [1, 8],
            in_progress: false,
            options: [0, 0, 0],
            flags: 0,
        }];
        session.arrange();
        assert_eq!(session.listed.len(), 1, "listed as heard");
        session.refill_games();
        assert!(session.listed.is_empty(), "the browser has heard of none");
        assert!(session.heard.is_empty(), "and what was heard follows it");
        session.frame(&[], (1024, 768));
    }
}
