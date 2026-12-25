//! Where the LAN screen's controls are, for the storm to press, and ports of its own
//! (`crate::storm`).

use super::super::input::{hit, screen_rect};
use super::LanSession;

impl LanSession {
    /// The port the game this session hosts was given, once it has started.
    pub(crate) fn storm_game_port(&self) -> Option<u16> {
        let super::Network::Connecting(connecting) = &self.network else { return None };
        let port = connecting.game_port();
        assert!(port != Some(0), "a port given");
        port
    }

    /// Whoever sits in another's room looks for its game on `port`, where every copy of the game
    /// has the same one; anybody else goes on with a port the system chooses.
    pub(crate) fn storm_hear_port(&mut self, port: u16) {
        assert!(port != 0, "a port given");
        let joined = matches!(self.network, super::Network::Joined { .. });
        self.game_port = if joined { port } else { 0 };
        assert!(joined || self.game_port == 0, "its own");
    }

    /// Hosts a game; the ports it has, for others to find it on.
    pub(crate) fn storm_host(&mut self) -> lan::Ports {
        assert!(!self.closed, "a lobby open");
        assert!(self.game_port == 0, "ports of its own");
        self.host();
        self.ports
    }

    /// Joins a listed game, as a double click on its row does; whether one was listed.
    pub(crate) fn storm_join(&mut self) -> bool {
        assert!(!self.closed, "a lobby open");
        let browsing = matches!(self.network, super::Network::Browsing(_));
        let games = self.parts.games.filter(|_| browsing && !self.listed.is_empty());
        if let Some(games) = games {
            self.build.tree.node_mut(games).props.selected = 0;
            self.join();
        }
        assert!(browsing || games.is_none(), "from the game list");
        games.is_some()
    }

    /// The controls that take a click now, the open dialog's or the screen's: each one's middle
    /// and its two ends, and the rows of an open list. The game's and the files' ports are any
    /// the system gives from now on.
    pub(crate) fn storm_places(&mut self) -> Vec<(i32, i32)> {
        (self.game_port, self.transfer_port) = (0, 0);
        let modal = self.modal.as_ref().map(|m| (m.dialog, (m.rect.x, m.rect.y)));
        let (root, corner) = modal.unwrap_or((self.screen, (0, 0)));
        let tree = &self.build.tree;
        let mut places = Vec::new();
        for id in 0..tree.nodes.len() {
            let id = u32::try_from(id).expect("a bounded tree");
            let place = screen_rect(tree, root, id);
            let ends = [
                (place.x + place.width / 2, place.y + place.height / 2),
                (place.x + 8, place.y + 8),
                (place.right() - 6, place.bottom() - 6),
            ];
            let on = ends.into_iter().filter(|at| hit(tree, root, *at) == Some(id));
            places.extend(on.map(|(x, y)| (x + corner.0, y + corner.1)));
        }
        let input = if self.modal.is_some() { &self.modal_input } else { &self.input };
        for row in input.list.iter().flat_map(|list| (0..8).map(move |row| (list.rect, row))) {
            let (rect, row) = row;
            let y = rect.y + rect.height * (2 * row + 1) / 16;
            places.push((rect.x + rect.width / 3 + corner.0, y + corner.1));
        }
        assert!(places.len() <= tree.nodes.len() * 3 + 16, "three a control, and a list's rows");
        assert_eq!((self.game_port, self.transfer_port), (0, 0), "ports of its own");
        places
    }
}
