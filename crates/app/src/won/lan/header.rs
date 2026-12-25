//! The LAN game list's header in play: a click on a column's name sorts the games by it, a
//! second click the other way (`MultiListHeader` 006edd10, `MultiListArea` 006eec30), and the
//! box under the name keeps the games that match what it holds (`ServerListCtrl` 007b1db0).
//! The columns' rules are registered at 007b1330, and Empire Earth's two, the starting epoch
//! and the map type, at 0067bece: they compare at 0067c37b and 0067c48e and filter at 0067c3a2
//! and 0067c4de.

use super::*;
use std::cmp::Ordering;

/// The list's columns, by the names `ServerListCtrl.cfg` adds them with.
const COLUMNS: [&str; 6] = ["Icon", "Skill", "GameName", "Epoch", "MapType", "NumPlayers"];
const ICON: usize = 0;
const SKILL: usize = 1;
const NAME: usize = 2;
const EPOCH: usize = 3;
const MAP: usize = 4;
pub(super) const PLAYERS: usize = 5;

/// The entries every filter's list starts with: no filter, and adding or removing the text.
const NO_FILTER: i32 = 0;
const ADD_REMOVE: i32 = 1;
/// The filters a column keeps at most **[port]**.
const FILTERS_MAX: usize = 256;

/// The header's controls and what they ask for.
#[derive(Debug, Default)]
pub(super) struct Header {
    buttons: [Option<Id>; COLUMNS.len()],
    boxes: [Option<Id>; COLUMNS.len()],
    /// Each column's filters in its box's list, after the two fixed entries.
    filters: [Vec<String>; COLUMNS.len()],
    /// The texts the games shown were filtered by.
    applied: [String; COLUMNS.len()],
    /// The column sorted by and the one before it, which decides between equals.
    sorted: Option<(usize, usize)>,
    /// The way each column was last sorted, true downward.
    downward: [Option<bool>; COLUMNS.len()],
}

impl Header {
    /// The click on column `column`'s name: upward first, the other way when it is already the
    /// one sorted by, and as it last was when another column came between (006edd10).
    fn click(&mut self, column: usize) {
        assert!(column < COLUMNS.len(), "a column");
        let now = self.sorted.map_or(0, |s| s.0);
        let again = self.sorted.is_some() && now == column;
        self.downward[column] = match self.downward[column] {
            Some(downward) if again => Some(!downward),
            Some(downward) => Some(downward),
            None => Some(false),
        };
        self.sorted = Some((column, now));
        assert!(self.downward[column].is_some(), "sorted one way");
    }
}

/// The numbers a filter takes, from its words (007b0500): `4` or `=4`, `<4`, `<=4`, `>4`,
/// `>=4`, each narrowing the last; none when no word is one of these.
fn range(text: &str) -> Option<(i32, i32)> {
    let (mut low, mut high) = (-100_000, 100_000);
    let mut read = false;
    for word in text.split(' ').filter(|w| !w.is_empty()).take(64) {
        let digits = word.trim_start_matches(['<', '>', '=']);
        let Ok(number) = digits.parse::<i32>() else { continue };
        let number = number.clamp(-100_000, 100_000);
        match &word[..word.len() - digits.len()] {
            "<=" => high = number,
            "<" => high = number - 1,
            ">=" => low = number,
            ">" => low = number + 1,
            "" | "=" => (low, high) = (number, number),
            _ => continue,
        }
        read = true;
    }
    assert!(low >= -100_000 && high <= 100_000, "within the bounds");
    assert!(read || (low, high) == (-100_000, 100_000), "only a word read narrows it");
    read.then_some((low, high))
}

/// The players' cell: those in the game of the most it takes, or alone without a most
/// (007b0c50).
pub(super) fn players_text(game: &Listed) -> String {
    let [players, most] = game.counts;
    let text = if most > 0 { format!("{players}/{most}") } else { players.to_string() };
    assert!(!text.is_empty(), "a number at least");
    assert_eq!(text.contains('/'), most > 0, "of a most only when there is one");
    text
}

/// Whether the players' filter keeps `game` (007b08a0): its words `Open` (anyone may join),
/// `Full` and `NotFull` and its numbers must all hold, and one with none of these keeps all.
fn players_pass(filter: &str, game: &Listed) -> bool {
    let filter = filter.to_lowercase();
    let asks = |word: &str| filter.split(' ').any(|w| w.starts_with(word));
    let players = i32::from(game.counts[0]);
    let most = if game.counts[1] == 0 { i32::MAX } else { i32::from(game.counts[1]) };
    let (low, high) = range(&filter).unwrap_or((-100_000, 100_000));
    assert!(players >= 0 && most > 0, "counts");
    (low <= players && players <= high)
        && (!asks("full") || players >= most)
        && (!asks("notfull") || players < most)
        && (!asks("open") || status_number(game) == 0x172)
}

/// Whether `text` holds `part`, whatever the case (`FindStringNoCase` 00713480).
fn holds(text: &str, part: &str) -> bool {
    text.to_lowercase().contains(&part.to_lowercase())
}

/// The number the first column sorts by: the icon's (007b0ae0).
fn status_number(game: &Listed) -> i32 {
    match (game.in_progress, game.flags) {
        (true, _) => 0x176,
        (_, flags) if flags & 2 != 0 => 0x175,
        (_, flags) if flags & 4 != 0 => 0x173,
        (_, flags) if flags & 1 != 0 => 0x174,
        _ => 0x172,
    }
}

impl LanSession {
    /// Finds the header's names and boxes and gives each box its filters: the script's
    /// (`DefaultFilter:`), the epochs and the map types (0067bece, 0067f0b9).
    pub(super) fn bind_header(&mut self) {
        let tree = &self.build.tree;
        let header = self.parts.games.and_then(|list| tree.holder(list));
        let Some(header) = header.and_then(|control| tree.node(control).props.parts[0]) else {
            return;
        };
        let columns = tree.node(header).added.clone();
        for (at, name) in COLUMNS.iter().enumerate() {
            let column =
                columns.iter().copied().find(|&c| tree.node(c).name.eq_ignore_ascii_case(name));
            let part = |key: &str| column.and_then(|c| descendant(tree, c, key));
            self.header.buttons[at] = part("Button").or_else(|| part("HeaderButton"));
            self.header.boxes[at] = part("ComboBox");
        }
        let entries = |option: u8| {
            let combo = self.panel.options.get(usize::from(option)).copied().flatten();
            combo.map(|c| tree.node(c).props.items.clone()).unwrap_or_default()
        };
        let skills = dialogs::string(&self.build, "SkillCombo");
        self.header.filters[SKILL] = skills.split(',').map(|f| f.trim().to_owned()).collect();
        let players = dialogs::string(&self.build, "NumPlayersCombo");
        self.header.filters[PLAYERS] = players.split(',').map(|f| f.trim().to_owned()).collect();
        self.header.filters[EPOCH] = entries(room::STARTING_EPOCH);
        self.header.filters[MAP] = self.generators.clone();
        self.header.filters[MAP].push(dialogs::scoped(&self.build, "GameOptionsCtrl", "GameType2"));
        for at in 0..COLUMNS.len() {
            self.header.filters[at].retain(|f| !f.is_empty());
            self.header.filters[at].truncate(FILTERS_MAX);
            if let Some(id) = self.header.boxes[at] {
                self.build.tree.node_mut(id).props.editable = true;
            }
            self.show_filters(at);
        }
        assert!(self.header.filters[MAP].len() <= FILTERS_MAX, "bounded");
        assert!(self.header.sorted.is_none(), "in the order heard until a click");
    }

    /// Fills a column's filter list: "(No Filter)", adding or removing what the box holds
    /// (007b2e10), then its filters.
    fn show_filters(&mut self, at: usize) {
        let Some(id) = self.header.boxes[at] else { return };
        let text = |key: &str| dialogs::scoped(&self.build, "ServerListCtrl", key);
        let typed = &self.build.tree.node(id).props.text;
        let change = if typed.is_empty() {
            text("AddRemove")
        } else if self.header.filters[at].contains(typed) {
            format!("{}{typed}\")", text("Remove"))
        } else {
            format!("{}{typed}\")", text("Add"))
        };
        let mut items = vec![text("NoFilter"), change];
        items.extend(self.header.filters[at].iter().cloned());
        assert!(items.len() >= 2, "the two fixed entries");
        self.build.tree.node_mut(id).props.items = items;
        assert!(self.header.filters[at].len() <= FILTERS_MAX, "bounded");
    }

    /// A click on a column's name or a choice in its filter's list (007b30b0); whether it was
    /// the header's.
    pub(super) fn header_action(&mut self, action: &Action) -> bool {
        let place = |list: &[Option<Id>], id: Id| list.iter().position(|&b| b == Some(id));
        match *action {
            Action::Clicked(id) => {
                let Some(column) = place(&self.header.buttons, id) else { return false };
                self.header.click(column);
            }
            Action::Selected { combo, entry } => {
                let Some(at) = place(&self.header.boxes, combo) else { return false };
                self.choose_filter(at, combo, entry);
            }
            _ => return false,
        }
        self.arrange();
        assert!(self.listed.len() <= self.heard.len(), "only games heard of");
        true
    }

    fn choose_filter(&mut self, at: usize, combo: Id, entry: i32) {
        let typed = self.build.tree.node(combo).props.text.clone();
        let filters = &mut self.header.filters[at];
        let chosen = match entry {
            NO_FILTER => String::new(),
            ADD_REMOVE if typed.is_empty() => typed,
            ADD_REMOVE => {
                if let Some(known) = filters.iter().position(|f| *f == typed) {
                    filters.remove(known);
                    String::new()
                } else {
                    if filters.len() < FILTERS_MAX {
                        filters.push(typed.clone());
                    }
                    typed
                }
            }
            _ => {
                let filter = usize::try_from(entry - 2).ok().and_then(|f| filters.get(f));
                filter.cloned().unwrap_or(typed)
            }
        };
        assert!(filters.len() <= FILTERS_MAX, "bounded");
        self.build.tree.node_mut(combo).props.text = chosen;
        self.show_filters(at);
        assert!(at < COLUMNS.len(), "a column");
    }

    /// Filters the games again when what a box holds has changed (the list's timer, 007b19b0).
    pub(super) fn poll_filters(&mut self) {
        let texts = self.filter_texts();
        if texts != self.header.applied {
            self.arrange();
            for at in 0..COLUMNS.len() {
                self.show_filters(at);
            }
        }
        assert_eq!(self.header.applied, texts, "as the boxes ask");
        assert!(self.listed.len() <= self.heard.len(), "only games heard of");
    }

    fn filter_texts(&self) -> [String; COLUMNS.len()] {
        self.header
            .boxes
            .map(|id| id.map(|id| self.build.tree.node(id).props.text.clone()).unwrap_or_default())
    }

    /// The games shown: those heard of that every filter keeps, sorted as the header asks,
    /// with the one selected kept selected (007b22d0).
    pub(super) fn arrange(&mut self) {
        let list = self.parts.games;
        let selected = list.map_or(-1, |id| self.build.tree.node(id).props.selected);
        let chosen =
            usize::try_from(selected).ok().and_then(|row| self.listed.get(row)).map(|g| g.lobby);
        self.header.applied = self.filter_texts();
        let mut games: Vec<Listed> =
            self.heard.iter().filter(|game| self.passes(game)).cloned().collect();
        if let Some((column, before)) = self.header.sorted {
            let downward = self.header.downward[column] == Some(true);
            games.sort_by(|a, b| {
                let order = self.compare(column, a, b).then_with(|| self.compare(before, a, b));
                if downward { order.reverse() } else { order }
            });
        }
        self.listed = games;
        let row = chosen.and_then(|lobby| self.listed.iter().position(|g| g.lobby == lobby));
        let row = row.and_then(|row| i32::try_from(row).ok()).unwrap_or(-1);
        if let Some(id) = list {
            self.build.tree.node_mut(id).props.selected = row;
        }
        assert!(self.listed.len() <= self.heard.len(), "only games heard of");
        assert!(row < 0 || chosen.is_some(), "the same game");
    }

    /// Whether every filter keeps `game`. A LAN game has no skill, so it counts as 0.
    fn passes(&self, game: &Listed) -> bool {
        let filters = &self.header.applied;
        let kept = (0..COLUMNS.len()).filter(|&at| !filters[at].is_empty()).all(|at| match at {
            SKILL => range(&filters[at]).is_none_or(|(low, high)| low <= 0 && 0 <= high),
            NAME => holds(&game.name, &filters[at]),
            EPOCH => holds(&self.epoch_text(game), &filters[at]),
            MAP => holds(&self.map_text(game), &filters[at]),
            PLAYERS => players_pass(&filters[at], game),
            _ => true,
        });
        assert!(kept || filters.iter().any(|f| !f.is_empty()), "only a filter hides a game");
        kept
    }

    /// The order of two games by a column's rule.
    fn compare(&self, column: usize, a: &Listed, b: &Listed) -> Ordering {
        match column {
            ICON => status_number(a).cmp(&status_number(b)),
            NAME => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            EPOCH => a.options[0].cmp(&b.options[0]),
            // By the players, then the fewer most first the other way (007b03e0).
            PLAYERS => (a.counts[0], b.counts[1]).cmp(&(b.counts[0], a.counts[1])),
            MAP => self.map_text(a).to_lowercase().cmp(&self.map_text(b).to_lowercase()),
            _ => Ordering::Equal,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Option<LanSession> {
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let ports = lan::Ports::free().ok()?;
        LanSession::open_on(&here, ("Tyler", (1920, 1080)), ports).ok()
    }

    /// The words a number's filter reads, as the lobby's sample filters write them.
    #[test]
    fn a_filter_reads_its_numbers() {
        assert_eq!(range("4"), Some((4, 4)));
        assert_eq!(range("<=2"), Some((-100_000, 2)));
        assert_eq!(range(">1 <=3"), Some((2, 3)));
        assert_eq!(range(">=7 <10"), Some((7, 9)));
        assert_eq!(range("NotFull"), None);
        assert_eq!(range("<"), None);
    }

    /// The players' cell and its filter's words and numbers, on a game of two of eight, a full
    /// one, and one only the invited may join.
    #[test]
    fn the_players_column_reads_its_words() {
        let game = |counts: [u16; 2], flags: u8| Listed {
            lobby: SocketAddr::from(([10, 0, 0, 1], 1)),
            name: "game".to_owned(),
            counts,
            in_progress: false,
            options: [0; 3],
            flags,
        };
        let (two, full, invited) = (game([2, 8], 0), game([8, 8], 0), game([1, 0], 2));
        assert_eq!(players_text(&two), "2/8");
        assert_eq!(players_text(&invited), "1");
        let kept = |filter: &str| [&two, &full, &invited].map(|g| players_pass(filter, g));
        assert_eq!(kept("Open"), [true, true, false]);
        assert_eq!(kept(">0 NotFull"), [true, false, true]);
        assert_eq!(kept("full"), [false, true, false]);
        assert_eq!(kept(">=2 <6"), [true, false, false]);
        assert_eq!(kept("nothing"), [true; 3]);
    }

    /// Clicks on the header and texts in its boxes order and choose the games shown, and the
    /// game selected stays selected. Skipped without the user's lobby scripts.
    #[test]
    fn the_header_sorts_and_filters_the_games() {
        let Some(mut session) = session() else { return };
        let game = |n: u16, name: &str, epoch: u8, map: u8| Listed {
            lobby: SocketAddr::from(([10, 0, 0, 1], n)),
            name: name.to_owned(),
            counts: [1, 8],
            in_progress: n == 3,
            options: [epoch, 0, map],
            flags: 0,
        };
        session.heard =
            vec![game(1, "bravo", 4, 0), game(2, "Alpha", 9, 1), game(3, "Charlie", 4, 1)];
        session.arrange();
        let names = |s: &LanSession| s.listed.iter().map(|g| g.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&session), ["bravo", "Alpha", "Charlie"], "as heard");
        let list = session.parts.games.expect("the list");
        session.build.tree.node_mut(list).props.selected = 0;
        let button = |s: &LanSession, at: usize| s.header.buttons[at].expect("a column's name");
        let by_name = button(&session, NAME);
        assert!(session.header_action(&Action::Clicked(by_name)));
        assert_eq!(names(&session), ["Alpha", "bravo", "Charlie"]);
        assert_eq!(session.build.tree.node(list).props.selected, 1, "bravo still");
        session.header_action(&Action::Clicked(by_name));
        assert_eq!(names(&session), ["Charlie", "bravo", "Alpha"], "the other way");
        // Equals by epoch are decided by the column before, the names.
        let by_epoch = button(&session, EPOCH);
        session.header_action(&Action::Clicked(by_epoch));
        assert_eq!(names(&session), ["bravo", "Charlie", "Alpha"]);
        // A typed text, in any case, then the map's own entry in its list, then neither.
        let name_box = session.header.boxes[NAME].expect("the name's filter");
        session.build.tree.node_mut(name_box).props.text = "AL".to_owned();
        session.poll_filters();
        assert_eq!(names(&session), ["Alpha"]);
        assert_eq!(session.build.tree.node(name_box).props.items[1], "(Add \"AL\")");
        session.header_action(&Action::Selected { combo: name_box, entry: NO_FILTER });
        assert_eq!(names(&session).len(), 3);
        let map_box = session.header.boxes[MAP].expect("the map type's filter");
        session.header_action(&Action::Selected { combo: map_box, entry: 2 });
        assert_eq!(names(&session), ["bravo"]);
        assert_eq!(session.build.tree.node(map_box).props.text, session.generators[0]);
        assert!(!session.header_action(&Action::Clicked(list)), "not the header's");
    }

    /// A filter typed is added to its box's list, and one the list has is removed from it.
    #[test]
    fn a_filter_is_added_and_removed() {
        let Some(mut session) = session() else { return };
        let name_box = session.header.boxes[NAME].expect("the name's filter");
        session.build.tree.node_mut(name_box).props.text = "bob".to_owned();
        session.header_action(&Action::Selected { combo: name_box, entry: ADD_REMOVE });
        assert_eq!(session.header.filters[NAME], ["bob"]);
        assert_eq!(session.build.tree.node(name_box).props.items[1], "(Remove \"bob\")");
        session.header_action(&Action::Selected { combo: name_box, entry: ADD_REMOVE });
        assert!(session.header.filters[NAME].is_empty());
        assert!(session.build.tree.node(name_box).props.text.is_empty());
    }
}
