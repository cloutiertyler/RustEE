//! The LAN screen's Direct Connect tab (`notes/neoee_host.md` 9, "Direct Connect"):
//! `DirectConnectCtrl`'s list of saved games, each kept under a name and an address, asked for
//! its summary by ping and joined at its address. Add (`ChangeDirectConnectEvent` 0, handled by
//! `LanLogic` 007cda50) opens `DirectConnectDialog`; Remove (event 1) takes the chosen game
//! out; Host Game hosts a game of type 3, which only this page's pings find.

use super::super::game_rows::GameRow;
use super::*;
use lan::details::{Answered, Asker};
use std::net::{SocketAddrV4, ToSocketAddrs};

/// The page's parts, its pings and what is open or chosen in its list.
#[derive(Debug, Default)]
pub(super) struct Page {
    /// The tab's index among the lobby's.
    pub tab: Option<usize>,
    pub list: Option<Id>,
    pub add: Option<Id>,
    pub remove: Option<Id>,
    pub join: Option<Id>,
    pub host: Option<Id>,
    pub refresh: Option<Id>,
    summary: Option<Id>,
    asker: Option<Asker>,
    /// The saved games in the list's order.
    listed: Vec<SocketAddrV4>,
    open: std::collections::BTreeSet<SocketAddrV4>,
    clicked: Option<(SocketAddrV4, std::time::Instant)>,
    /// The game hosted or joined was chosen on this tab, so leaving it comes back here.
    pub here: bool,
}

/// The address a person typed, as the original reads it (`IPAddr::IPAddr(string, port)`
/// 006ad5c0 and 007cda50): `host[:port]`, the port `port` without one or with one that is no
/// number, and a host name looked up. None when there is nothing to connect to.
pub(super) fn parse_address(text: &str, port: u16) -> Option<SocketAddrV4> {
    assert!(port != 0, "a port to fall back on");
    let text = text.trim();
    let (host, given) = text.split_once(':').unwrap_or((text, ""));
    let port = given.trim().parse::<u16>().ok().filter(|&p| p != 0).unwrap_or(port);
    if host.is_empty() {
        return None;
    }
    if let Ok(address) = host.parse::<Ipv4Addr>() {
        return Some(SocketAddrV4::new(address, port));
    }
    // The original shows a box while it looks the name up; the port waits **[port]**.
    let found = (host, port).to_socket_addrs().ok()?.find_map(|a| match a {
        SocketAddr::V4(a) => Some(a),
        SocketAddr::V6(_) => None,
    });
    assert!(found.is_none_or(|a| a.port() == port), "the port asked for");
    found
}

impl Page {
    /// Finds the parts on the tab's page; none without the scripts' page.
    pub(super) fn find(tree: &Tree, tabs: Option<Id>) -> Page {
        let Some(tabs) = tabs else { return Page::default() };
        let list = tree.node(tabs).props.tabs.clone();
        let named = |t: &(Id, Id)| tree.node(t.1).name.eq_ignore_ascii_case("DirectConnectTab");
        let Some(tab) = list.iter().position(named) else { return Page::default() };
        let page = list[tab].1;
        let part = |name: &str| descendant(tree, page, name);
        let games = part("ServerList").map(|c| descendant(tree, c, "ServerList").unwrap_or(c));
        let found = Page {
            tab: Some(tab),
            list: games,
            add: part("AddButton"),
            remove: part("RemoveButton"),
            join: part("JoinGameButton"),
            host: part("HostGameButton"),
            refresh: part("RefreshListButton"),
            summary: part("ServerListSummary"),
            ..Page::default()
        };
        assert!(found.tab.is_some_and(|t| t < list.len()), "a tab of the lobby's");
        found
    }
}

impl LanSession {
    /// Add's OK: the game is saved and listed, and asked for (007cda50). Without a name it is
    /// called by its address, and an address that names no machine adds nothing.
    pub(super) fn add_direct(&mut self, name: &str, address: &str) {
        let Some(found) = parse_address(address, lan::Ports::ORIGINAL.lobby) else { return };
        let name = if name.is_empty() { address.trim() } else { name };
        self.options.save_direct(found, name);
        self.save_options();
        self.ask_direct(found);
        self.show_direct();
        assert!(self.direct.tab.is_some(), "added from the tab");
        assert!(found.port() != 0, "somewhere to connect to");
    }

    /// Keeps the lobby's options, when this session has a folder for them.
    pub(super) fn save_options(&mut self) {
        if let Some(here) = &self.options_dir {
            self.options.save(here);
        }
        assert!(self.options.direct.len() <= super::super::options::DIRECT_MAX, "bounded");
    }

    /// Pings the saved game at `address`, for its details too when its row is open.
    fn ask_direct(&mut self, address: SocketAddrV4) {
        if self.direct.asker.is_none() {
            self.direct.asker = Asker::open_direct().ok();
        }
        assert!(address.port() != 0, "somewhere to ask");
        let details = self.direct.open.contains(&address);
        if let Some(asker) = &mut self.direct.asker {
            asker.ask_summary(address.into(), details);
        }
        assert!(self.options.direct.len() <= super::super::options::DIRECT_MAX, "saved games");
    }

    /// Asks every saved game again (Refresh List, and the screen's opening: 007ce410).
    pub(super) fn ask_every_direct(&mut self) {
        let saved: Vec<SocketAddrV4> = self.options.direct.keys().copied().collect();
        assert!(saved.len() <= super::super::options::DIRECT_MAX, "bounded");
        for address in saved {
            self.ask_direct(address);
        }
        self.show_direct();
        assert!(
            self.direct.list.is_none() || self.direct.listed.len() == self.options.direct.len()
        );
    }

    /// Remove: the chosen game leaves the list and the saved ones.
    pub(super) fn remove_direct(&mut self) {
        let Some(address) = self.chosen_direct() else { return };
        self.options.remove_direct(address);
        self.save_options();
        self.direct.open.remove(&address);
        if let Some(asker) = &mut self.direct.asker {
            asker.forget(address.into());
        }
        if let Some(list) = self.direct.list {
            self.build.tree.node_mut(list).props.selected = -1;
        }
        self.show_direct();
        assert!(!self.options.direct.contains_key(&address), "removed");
        assert!(!self.direct.open.contains(&address), "and closed");
    }

    fn chosen_direct(&self) -> Option<SocketAddrV4> {
        let list = self.direct.list?;
        let row = usize::try_from(self.build.tree.node(list).props.selected).ok()?;
        let chosen = self.direct.listed.get(row).copied();
        assert!(chosen.is_none_or(|a| a.port() != 0), "an address to join");
        assert!(self.direct.listed.len() <= super::super::options::DIRECT_MAX, "bounded");
        chosen
    }

    /// Join Game: the chosen game's lobby is connected to at its address, whether or not it
    /// has answered a ping (`AllowJoinGameWithoutPing` is the Internet's alone, 007db860).
    pub(super) fn join_direct(&mut self) {
        if matches!(self.network, Network::Hosting(_) | Network::Joined { .. }) {
            self.ask_to_leave();
            return;
        }
        let Some(address) = self.chosen_direct() else {
            self.note("choose a game to join");
            return;
        };
        let game = self.direct_game(address);
        assert_eq!(game.lobby, SocketAddr::from(address), "the chosen one");
        self.direct.here = true;
        self.join_listed(game);
        assert!(!matches!(self.network, Network::Idle), "settled");
    }

    /// The saved game at `address` as a list's game: what its ping answered, else its name.
    fn direct_game(&self, address: SocketAddrV4) -> Listed {
        let answered = self.answered_direct(address);
        let saved = self.options.direct.get(&address).cloned().unwrap_or_default();
        assert!(!saved.is_empty(), "a saved game has a name");
        assert!(address.port() != 0, "and a port");
        let (name, counts, options, flags, in_progress) = match answered {
            Some(a) => (a.name, a.counts, a.options, a.flags, a.in_progress),
            None => (saved, [0; 2], [0; 3], 0, false),
        };
        Listed { name, lobby: address.into(), counts, in_progress, options, flags }
    }

    fn answered_direct(&self, address: SocketAddrV4) -> Option<Answered> {
        self.direct.asker.as_ref().and_then(|a| a.known(address.into()).summary)
    }

    /// The answers to the pings.
    pub(super) fn poll_direct(&mut self) {
        let count = u32::try_from(self.generators.len()).unwrap_or(GENERATORS_DEFAULT);
        let changed = self.direct.asker.as_mut().is_some_and(|a| a.poll(count));
        if changed {
            self.show_direct();
        }
        assert!(!changed || self.direct.asker.is_some(), "an answer to a ping of ours");
        assert!(self.direct.listed.len() <= super::super::options::DIRECT_MAX, "bounded");
    }

    /// A click on the list, as on the LAN list's: the first column opens the row, the rest
    /// selects the game and a double click joins it.
    pub(super) fn pick_direct(&mut self, list: Id) {
        let (toggled, selected) = self.row_click(list);
        if let Some(&address) = toggled.and_then(|row| self.direct.listed.get(row)) {
            if !self.direct.open.remove(&address) {
                self.direct.open.insert(address);
                self.ask_direct(address);
            }
        }
        let chosen = usize::try_from(selected).ok();
        let chosen = chosen.and_then(|row| self.direct.listed.get(row).copied());
        let now = std::time::Instant::now();
        let click = chosen.map(|address| (address, now));
        let before = std::mem::replace(&mut self.direct.clicked, click);
        let double = before.zip(click).is_some_and(|(before, click)| {
            before.0 == click.0
                && now.saturating_duration_since(before.1) < crate::select::DOUBLE_CLICK
        });
        self.show_direct();
        if double {
            self.direct.clicked = None;
            self.join_direct();
        }
        assert!(toggled.is_none() || selected < 0, "the first column opens, it never selects");
    }

    /// The list's rows: each saved game in the address's order, with what its ping answered,
    /// its name the host's once it has (007923e0 writes it over the saved one).
    pub(super) fn show_direct(&mut self) {
        let Some(list) = self.direct.list else { return };
        let chosen = self.chosen_direct();
        self.direct.listed = self.options.direct.keys().copied().collect();
        let mut rows = Vec::new();
        let mut beside = Vec::new();
        for &address in &self.direct.listed {
            let game = self.direct_game(address);
            let answered = self.answered_direct(address);
            let query = self.direct.asker.as_ref().map(|a| a.known(address.into()));
            let ping = match (&answered, query) {
                (Some(a), _) => a.millis.to_string(),
                (None, Some(q)) => {
                    let key = if q.waiting() { "Pinging" } else { "PingFailed" };
                    dialogs::scoped(&self.build, "ServerListCtrl", key)
                }
                (None, None) => String::new(),
            };
            let of_game = |text: String| if answered.is_some() { text } else { String::new() };
            rows.push(vec![
                String::new(),
                String::new(),
                game.name.clone(),
                address.to_string(),
                of_game(self.epoch_text(&game)),
                of_game(self.map_text(&game)),
                of_game(header::players_text(&game)),
                ping,
            ]);
            beside.push(self.direct_row(&game, address));
        }
        let count = rows.len();
        let row = chosen.and_then(|a| self.direct.listed.iter().position(|&l| l == a));
        let selected = row.and_then(|row| i32::try_from(row).ok()).unwrap_or(-1);
        let props = &mut self.build.tree.node_mut(list).props;
        (props.rows, props.game_rows, props.selected) = (rows, beside, selected);
        if let Some(summary) = self.direct.summary {
            let template = dialogs::string(&self.build, "ListSummary");
            let count = count.to_string();
            let text = template.replace("<s1>", &count).replace("<s2>", &count);
            self.build.tree.node_mut(summary).props.text = text;
        }
        // Remove and Join Game wait for a game to be chosen (`original-lan-direct-connect.png`
        // has both grey over an empty list).
        for button in [self.direct.remove, self.direct.join].into_iter().flatten() {
            self.build.tree.node_mut(button).props.enabled = selected >= 0;
        }
        assert_eq!(self.direct.listed.len(), self.options.direct.len(), "every saved game");
    }

    /// A row's icons and, when it is open, its details.
    fn direct_row(&self, game: &Listed, address: SocketAddrV4) -> GameRow {
        assert_eq!(game.lobby, SocketAddr::from(address), "its own row");
        let open = self.direct.open.contains(&address);
        let under = open.then(|| {
            let known = self.direct.asker.as_ref().map(|a| a.known(address.into()));
            self.under_of(known.unwrap_or_default())
        });
        self.row_beside(game, under)
    }
}

#[cfg(test)]
mod tests;
