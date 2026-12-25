//! The LAN game list in play: opening a row asks its host for the game's details
//! (`WONAPI::ServerDetailsItem`'s click at 007b02a0, `lan::details`), and the list shows them
//! under the row as `EELobbyServerDetailsItem` (0067b9cd) does.

use super::super::game_rows::{Columns, GameRow, Under, row_at};
use super::*;
use lan::details::{Asker, GameDetails, Query};

/// The open rows, by their game's lobby, and the pings for their details.
#[derive(Debug, Default)]
pub(super) struct Opened {
    asker: Option<Asker>,
    open: std::collections::BTreeSet<SocketAddr>,
    /// The last click on a game's line, for the double click that joins it.
    clicked: Option<(SocketAddr, std::time::Instant)>,
}

impl LanSession {
    /// A click on the game list. The first column of a row's own line opens or closes the row
    /// (007b02a0) and the rest of the line selects the game, a double click joining it
    /// (007b2d30); anywhere else selects none (007b0260, 006e6160).
    pub(super) fn pick_game(&mut self, list: Id) {
        let (toggled, selected) = self.row_click(list);
        if let Some(row) = toggled {
            self.toggle_game(row);
        }
        let game = usize::try_from(selected).ok().and_then(|row| self.listed.get(row));
        let now = std::time::Instant::now();
        let click = game.map(|game| (game.lobby, now));
        let before = std::mem::replace(&mut self.opened.clicked, click);
        let double = before.zip(click).is_some_and(|(before, click)| {
            before.0 == click.0
                && now.saturating_duration_since(before.1) < crate::select::DOUBLE_CLICK
        });
        if double {
            self.opened.clicked = None;
            self.join();
        }
        assert!(toggled.is_none() || selected < 0, "the first column opens, it never selects");
    }

    /// Opens or closes the `row`th game's details; opening asks for them again.
    fn toggle_game(&mut self, row: usize) {
        let Some(game) = self.listed.get(row) else { return };
        let lobby = game.lobby;
        let was_open = self.opened.open.contains(&lobby);
        if !self.opened.open.remove(&lobby) {
            self.opened.open.insert(lobby);
            if self.opened.asker.is_none() {
                self.opened.asker = Asker::open().ok();
            }
            if let Some(asker) = &mut self.opened.asker {
                asker.ask(lobby);
            }
        }
        assert!(self.opened.open.len() <= self.listed.len(), "a listed game each");
        assert_ne!(self.opened.open.contains(&lobby), was_open, "opened or closed");
        self.show_games();
    }

    /// The answers to the open rows' pings; a game gone from the list is forgotten closed.
    pub(super) fn poll_details(&mut self) {
        let count = u32::try_from(self.generators.len()).unwrap_or(GENERATORS_DEFAULT);
        if let Some(asker) = &mut self.opened.asker {
            asker.poll(count);
        }
        let listed = &self.listed;
        self.opened.open.retain(|lobby| listed.iter().any(|game| game.lobby == *lobby));
        assert!(self.opened.open.len() <= self.listed.len(), "a listed game each");
        assert!(self.opened.asker.is_some() || self.opened.open.is_empty() || count > 0);
    }

    /// The `game`'s row beside its cells: its icons and, when it is open, its details.
    pub(super) fn game_row(&self, game: &Listed) -> GameRow {
        let open = self.opened.open.contains(&game.lobby);
        let under = open.then(|| {
            let asker = self.opened.asker.as_ref();
            self.under_of(asker.map(|a| a.known(game.lobby)).unwrap_or_default())
        });
        assert_eq!(under.is_some(), open, "details for an open row");
        self.row_beside(game, under)
    }

    /// A row's icons (007b0b40, 007b0ae0), with what stands `under` it when it is open.
    pub(super) fn row_beside(&self, game: &Listed, under: Option<Under>) -> GameRow {
        let icon = |key| dialogs::image(&self.build, "ServerListCtrl", key);
        let open = under.is_some();
        let status = match (game.in_progress, game.flags) {
            (true, _) => "GameInProgress",
            (_, flags) if flags & 2 != 0 => "GameNotInvited",
            (_, flags) if flags & 4 != 0 => "GameAskToJoin",
            (_, flags) if flags & 1 != 0 => "GameHasPassword",
            _ => "GameNone",
        };
        let row = GameRow {
            in_progress: game.in_progress,
            expander: icon(if open { "GameExpanded" } else { "GameNotExpanded" }),
            status: icon(status),
            under,
        };
        assert_eq!(row.under.is_some(), open, "details under an open row only");
        assert_eq!(row.in_progress, game.in_progress);
        row
    }

    /// What stands under an open row whose game is known as `known`: its details, "Querying"
    /// while they are asked for or "Query Failed." (007b0da0).
    pub(super) fn under_of(&self, known: Query) -> Under {
        let waiting = known.waiting();
        let Some(details) = known.details else {
            let key = if waiting { "Querying" } else { "QueryFailed" };
            return Under::Text(dialogs::scoped(&self.build, "ServerListCtrl", key));
        };
        let columns = self.detail_columns(&details);
        assert_eq!(columns.players.len(), details.players.len(), "everyone");
        assert!(columns.columns.iter().all(|c| c.len() < 9), "within the details' height");
        Under::Details(Box::new(columns))
    }

    /// Where the pointer's click on a games list falls: the row it opens or closes (its first
    /// column) and the row it selects, -1 for none.
    pub(super) fn row_click(&mut self, list: Id) -> (Option<usize>, i32) {
        let place = screen_rect(&self.build.tree, self.screen, list);
        let font = self.build.font(list, &self.build.tree.node(list).props.font);
        let line = self.build.measure_height(&font);
        let height = line + 2;
        let rows = &self.build.tree.node(list).props.game_rows;
        let down = scroll::list_bar(&self.build, list, place).map_or(0, |b| b.offset);
        let found = row_at(rows, height, line, self.pointer.1 - place.y + down);
        let first = super::super::controls::list_columns(&self.build.tree, list)
            .first()
            .map_or(0, |column| column.1);
        let inside = self.pointer.0 - place.x;
        let on_line = found.filter(|f| f.1 <= height).and_then(|f| i32::try_from(f.0).ok());
        let selected = on_line.filter(|_| inside > first).unwrap_or(-1);
        self.build.tree.node_mut(list).props.selected = selected;
        let toggled = on_line.filter(|_| inside <= first).and_then(|row| row.try_into().ok());
        assert!(height > 0, "rows have height");
        assert!(selected < 0 || first < inside, "the first column opens, it never selects");
        (toggled, selected)
    }

    /// The texts of 0067b9cd: a list option's entry (0067b879, empty past the list), the map
    /// type's name, the epochs' (0067b93c), the unit limit as a number (0067b8bf), the wonders
    /// as a number or "Off" (0067b8f6), and the checks as their two words (0067b994).
    fn detail_columns(&self, details: &GameDetails) -> Columns {
        let text = |key: &str| dialogs::scoped(&self.build, "GameOptionsCtrl", key);
        let value = |option: u8| details.options[usize::from(option)];
        let entry = |option: u8| {
            let entry = u8::try_from(value(option)).ok();
            entry.and_then(|v| self.item_of(option, v)).unwrap_or_default()
        };
        let check = |option| text(if value(option) == 0 { "OptionOff" } else { "OptionOn" });
        let map = usize::try_from(value(room::MAP_TYPE)).ok();
        let map = map.and_then(|m| self.generators.get(m)).cloned().unwrap_or_default();
        let wonders = match value(room::WONDERS) {
            0 => text("WondersOff"),
            count => count.to_string(),
        };
        let names = |keys: &[&str]| keys.iter().map(|key| text(key)).collect::<Vec<_>>();
        let columns = [
            names(&[
                "GameType",
                "MapSize",
                "MapType",
                "Resources",
                "StartingEpoch",
                "EndingEpoch",
                "GameUnitLimit",
                "GameVariant",
            ]),
            vec![
                entry(room::GAME_TYPE),
                entry(room::MAP_SIZE),
                map,
                entry(room::RESOURCES),
                entry(room::STARTING_EPOCH),
                entry(room::ENDING_EPOCH),
                value(room::UNIT_LIMIT).to_string(),
                entry(room::VARIANT),
            ],
            names(&[
                "DifficultyLevel",
                "GameSpeed",
                "RevealMap",
                "UseCustomCivs",
                "LockTeams",
                "LockSpeed",
                "NumberOfWonders",
            ]),
            vec![
                entry(room::DIFFICULTY),
                entry(room::SPEED),
                check(room::REVEAL_MAP),
                check(room::CUSTOM_CIVILIZATIONS),
                check(room::LOCK_TEAMS),
                check(room::LOCK_SPEED),
                wonders,
            ],
        ];
        assert_eq!(columns[0].len(), columns[1].len(), "a value a name");
        assert_eq!(columns[2].len(), columns[3].len(), "a value a name");
        let players_label = dialogs::scoped(&self.build, "EELobbyInterface", "Players");
        Columns { columns, players_label, players: details.players.clone() }
    }
}
