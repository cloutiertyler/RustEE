//! The players tab's tech tree page: which techs a player may ever research.
//!
//! **The original [sure].** `CreateTechControls` (`EESEPlayerScreen`'s fifth page) puts four radio
//! buttons (Units, Buildings, Heroes, Technologies), a list of the techs enabled (control 0x154)
//! and one of those disabled (0x155), four buttons between them (0x156 to 0x159) and Display
//! Epochs (0x15e). The techs of each radio are made once: every tech that makes a class goes by
//! it, a building (its slot 21), a hero (unit kind 0x1b) or any other unit, and the rest are the
//! Technologies (00566600). `FillTechLists` 0056676c then lists those with `listed` set
//! (`+0x7e`), by name, or by epoch and name with `"%d: "` before each while Display Epochs is
//! ticked (`FUN_00587a5f`).
//!
//! `EESEBSelect::Select` 00563603 moves the line chosen, or every line, to the other list, once
//! at the press and again while the button is held (0056354f, 005635d6): `FUN_00587781` sets
//! each tech's disabled flag (`EETechTreeNode::SetDisabled` 005bf3b3 with its spreading, so a
//! tech disabled takes every tech that needs it, and one enabled brings every tech it needs),
//! fills both lists again and chooses the next line left in the list moved from, else the one
//! before it, else the first. `CopyData` 005874e6 gathers the lines the chosen one's move would
//! take with it, and `DrawPolygons` 0058765f draws a bar of pure blue behind each (`GEColor` is red,
//! green, blue). [`Held`] is the button held.
//!
//! **The port's [port].** The flag goes into the
//! player's stored tech tree, the third of an entry's three. A player whose record holds no tech tree (a blank map's,
//! as the port writes them) has an empty page.

use super::Editing;
use super::boxes::{self, Open, PanelBox};
use super::panel::{Action, Control, Widget, button, label, rect};
use super::player_pages::{Lists, heading};
use super::tools::PlayerRow;
use std::collections::{BTreeMap, BTreeSet};

/// The lines a list shows at once: 22 of 20 pixels in the original's 450.
const LINES: usize = 22;

/// The four radio buttons, in their order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Group {
    #[default]
    Units,
    Buildings,
    Heroes,
    Technologies,
}

/// Each radio button and its caption.
const GROUPS: [(Group, &str); 4] = [
    (Group::Units, "Units"),
    (Group::Buildings, "Buildings"),
    (Group::Heroes, "Heroes"),
    (Group::Technologies, "Technologies"),
];

/// A tech the page lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Listed {
    pub id: i32,
    pub name: String,
    pub group: Group,
}

/// The techs of the page, and the whole tree by id, for what needs what.
#[derive(Clone, Debug, Default)]
pub(super) struct Techs {
    /// Sorted by name.
    pub listed: Vec<Listed>,
    pub nodes: Vec<game::techs::Tech>,
}

/// One of the two lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Enabled,
    Disabled,
}

/// What a press on the page asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Press {
    Show(Group),
    Epochs,
    Pick(Side, i32),
    /// Half a page of a list up or down.
    Scroll(Side, bool),
    /// The line chosen in a list, moved to the other; or every line.
    Move(Side),
    MoveAll(Side),
}

/// The page's radio, its box, and each list's first line and chosen tech.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Choice {
    pub group: Group,
    pub epochs: bool,
    pub top: [usize; 2],
    pub chosen: [Option<i32>; 2],
}

/// A `>` or `<` button held (`EESEBSelect::ButtonDown` 0056354f): its first move was at the
/// press, the next is 500 ms on (the poll 00919dd0) and the others 200 ms apart (00919da8), one
/// an update however many have passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Held {
    pub press: Press,
    since: u64,
    repeating: bool,
}

/// The delay before a held button's second move and between the others, in milliseconds.
const HELD_DELAY: u64 = 500;
const HELD_INTERVAL: u64 = 200;

impl Held {
    /// The button `press` goes down at `now`, if it is one that repeats.
    pub(super) fn start(press: Press, now: u64) -> Option<Held> {
        let held =
            matches!(press, Press::Move(_)).then_some(Held { press, since: now, repeating: false });
        assert!(held.is_none_or(|h| h.press == press), "the button pressed");
        assert!(held.is_none_or(|h| !h.repeating), "the delay first");
        held
    }

    /// One update at `now`: whether the button moves a line again.
    pub(super) fn update(&mut self, now: u64) -> bool {
        let passed = now.saturating_sub(self.since);
        let wait = if self.repeating { HELD_INTERVAL } else { HELD_DELAY };
        let act = passed >= wait;
        if act {
            // `TMPoll::Poll` moves its start on by the whole intervals; `Start` takes the time.
            let whole = self.since + passed / HELD_INTERVAL * HELD_INTERVAL;
            self.since = if self.repeating { whole } else { now };
            self.repeating = true;
        }
        assert!(self.since <= now || !act, "a start no later than now");
        assert!(self.repeating || !act, "repeating once it has acted");
        act
    }
}

impl Side {
    fn at(self) -> usize {
        match self {
            Side::Enabled => 0,
            Side::Disabled => 1,
        }
    }
}

/// The epoch a tech's line is under (`FUN_00587a5f`): an epoch's own, else the id's thousands.
fn epoch_of(id: i32) -> i32 {
    let epoch = if (0..14).contains(&id) { id } else { id / 1000 - 1 };
    assert!(!(0..14).contains(&id) || epoch == id, "an epoch is its own");
    assert!(epoch >= i32::MIN / 1000 - 1, "a bounded quotient");
    epoch
}

impl Techs {
    /// The techs from `dbtechtree`'s records and the names of `lines` (the trigger forms' list of
    /// every listed tech, sorted by name), `group` giving the radio of a class.
    pub(super) fn of(
        lines: &[super::combos::TechLine],
        techs: &[game::techs::Tech],
        group: &dyn Fn(i32) -> Group,
    ) -> Techs {
        let objects: BTreeMap<i32, i32> = techs.iter().map(|t| (t.id, t.object)).collect();
        let listed: Vec<Listed> = lines
            .iter()
            .filter_map(|line| {
                let id = i32::try_from(line.id).ok()?;
                let group = objects.get(&id).map_or(Group::Technologies, |o| group(*o));
                Some(Listed { id, name: line.name.clone(), group })
            })
            .collect();
        assert!(listed.len() <= lines.len(), "a line a tech");
        assert!(listed.windows(2).all(|w| w[0].name <= w[1].name), "sorted by name");
        Techs { listed, nodes: techs.to_vec() }
    }

    /// Whether `tech` is `other` or needs it, at once or through others.
    fn depends_on(&self, tech: i32, other: i32) -> bool {
        let found = self.nodes.binary_search_by_key(&tech, |t| t.id);
        assert!(self.nodes.windows(2).all(|w| w[0].id < w[1].id), "sorted by id");
        assert!(self.nodes.len() <= game::techs::TECH_COUNT_MAX, "a bounded tree");
        found.is_ok_and(|at| game::techs::depends_on(&self.nodes, &self.nodes[at], other))
    }

    /// The lines of `side` for a player whose disabled techs are `off`, in the page's order.
    fn side(&self, choice: &Choice, side: Side, off: &BTreeSet<i32>) -> Vec<&Listed> {
        let disabled = side == Side::Disabled;
        let mut lines: Vec<&Listed> = self
            .listed
            .iter()
            .filter(|t| t.group == choice.group && off.contains(&t.id) == disabled)
            .collect();
        if choice.epochs {
            lines.sort_by_key(|t| epoch_of(t.id));
        }
        assert!(lines.len() <= self.listed.len(), "a line a tech");
        assert!(lines.iter().all(|t| t.group == choice.group), "the radio's techs");
        lines
    }
}

/// The players' names, and which of them is player `player`.
fn names(rows: &[PlayerRow], player: u32) -> (Vec<String>, usize) {
    let at = rows.iter().position(|r| r.index == player).unwrap_or(0);
    let names: Vec<String> = rows.iter().map(|r| r.name.clone()).collect();
    assert!(names.is_empty() || at < names.len(), "a player of the list");
    assert!(names.len() <= 16, "at most sixteen players");
    (names, at)
}

/// The Player caption at (5, 50) (0056575b) and, under it, the combo box of the players (0x149,
/// which 00566307 puts at (5, 74)).
pub(super) fn player_box(
    (rows, player): (&[PlayerRow], u32),
    (lists, open): (&Lists, Open),
    all: &mut Vec<Control>,
) {
    let (names, at) = names(rows, player);
    all.push(heading(lists.word(0x502b), (5.0, 50.0), 139.0));
    let r = rect(5.0, 74.0, 139.0, 19.0);
    boxes::combo((PanelBox::TechPlayer, r), (&names, at), open, all);
    assert!(all.len() >= 2, "the caption and the box");
}

/// The players' list, if open, over the page's other controls.
pub(super) fn open_list((rows, player): (&[PlayerRow], u32), open: Open, all: &mut Vec<Control>) {
    let Some(open) = open.filter(|(which, _)| *which == PanelBox::TechPlayer) else { return };
    let (names, at) = names(rows, player);
    if !names.is_empty() {
        boxes::list((&names, at), open, all);
    }
    assert!(!all.is_empty(), "over the page's controls");
}

/// The page's controls for a player whose disabled techs are `off`, or none without a tree.
pub(super) fn controls(
    choice: &Choice,
    techs: &Techs,
    off: Option<&BTreeSet<i32>>,
    all: &mut Vec<Control>,
) {
    let Some(off) = off else {
        all.push(label(245.0, 74.0, "This player has no tech tree"));
        return;
    };
    let before = all.len();
    all.push(heading("Unit Types", (5.0, 200.0), 139.0));
    for (at, (group, caption)) in GROUPS.iter().enumerate() {
        #[allow(clippy::cast_precision_loss, reason = "four buttons")]
        let r = rect(5.0, 220.0 + at as f32 * 25.0, 139.0, 23.0);
        let on = *group == choice.group;
        let mut radio = button(r, caption, Action::Tech(Press::Show(*group)), on);
        radio.widget = Widget::RadioButton;
        all.push(radio);
    }
    let shown = Action::Tech(Press::Epochs);
    let mut box_ = button(rect(5.0, 370.0, 149.0, 16.0), "Display Epochs", shown, choice.epochs);
    box_.widget = Widget::CheckBox;
    all.push(box_);
    list(choice, (techs, off), (Side::Enabled, 245.0, "Enable Technologies"), all);
    list(choice, (techs, off), (Side::Disabled, 545.0, "Disable Technologies"), all);
    for (y, text, press) in [
        (240.0, ">", Press::Move(Side::Enabled)),
        (271.0, "<", Press::Move(Side::Disabled)),
        (302.0, ">>", Press::MoveAll(Side::Enabled)),
        (333.0, "<<", Press::MoveAll(Side::Disabled)),
    ] {
        all.push(button(rect(500.0, y, 39.0, 24.0), text, Action::Tech(press), false));
    }
    assert!(all.len() >= before + GROUPS.len() + 6, "the radios, the box and the buttons");
    assert!(GROUPS.iter().any(|(g, _)| *g == choice.group), "a radio chosen");
}

/// One list: its caption, the lines from its first, and the two buttons that scroll it.
fn list(
    choice: &Choice,
    (techs, off): (&Techs, &BTreeSet<i32>),
    (side, x, caption): (Side, f32, &str),
    all: &mut Vec<Control>,
) {
    all.push(heading(caption, (x, 50.0), 249.0));
    let lines = techs.side(choice, side, off);
    let chosen = choice.chosen[side.at()];
    let top = choice.top[side.at()].min(lines.len().saturating_sub(LINES));
    for (row, line) in lines.iter().skip(top).take(LINES).enumerate() {
        // The lines a move of the chosen one takes along: those that need it, or that it needs.
        let along = chosen.is_some_and(|chosen| {
            chosen != line.id
                && match side {
                    Side::Enabled => techs.depends_on(line.id, chosen),
                    Side::Disabled => techs.depends_on(chosen, line.id),
                }
        });
        let epoch =
            if choice.epochs { format!("{}: ", epoch_of(line.id) + 1) } else { String::new() };
        let text = format!("{epoch}{}", line.name);
        #[allow(clippy::cast_precision_loss, reason = "22 rows")]
        let r = rect(x, 74.0 + row as f32 * 20.0, 226.0, 19.0);
        let pick = Action::Tech(Press::Pick(side, line.id));
        let mut control = button(r, &text, pick, chosen == Some(line.id));
        control.widget = if along { Widget::MarkedLine } else { Widget::Line };
        all.push(control);
    }
    if lines.len() > LINES {
        for (y, text, down) in [(74.0, "-", false), (494.0, "+", true)] {
            let scroll = Action::Tech(Press::Scroll(side, down));
            all.push(button(rect(x + 228.0, y, 20.0, 19.0), text, scroll, false));
        }
    }
    assert!(top <= lines.len(), "a first line of the list");
    assert!(all.iter().all(|c| c.rect.bottom <= super::panel::DESIGN.1), "on the design");
}

impl Editing {
    /// Player `player`'s disabled techs in the scenario, or none when it has no tech tree.
    pub(super) fn techs_off(&self, player: u32) -> Option<BTreeSet<i32>> {
        let mut off = None;
        let _ = scenario::players::read(
            &self.players,
            &mut |p| {
                if p.index == player && p.epoch.is_some() {
                    off = Some(p.tech_states().filter(|t| t.disabled).map(|t| t.id).collect());
                }
            },
            &mut |_| {},
        );
        assert!(!self.players.is_empty(), "a players chunk");
        assert!(player < scenario::players::DIPLOMACY_SLOTS, "a player slot");
        off
    }

    /// A press on the page, techs moved being one step of the history.
    pub(super) fn press_tech_page(
        &mut self,
        player: u32,
        press: Press,
        (choice, techs): (&mut Choice, &Techs),
    ) {
        if matches!(press, Press::Move(_) | Press::MoveAll(_)) {
            self.edit(|e| e.press_tech(player, press, choice, techs));
        } else {
            let changed = self.press_tech(player, press, choice, techs);
            assert!(!changed, "only a move edits");
        }
        assert!(!self.players.is_empty(), "a players chunk");
    }

    /// A press on the page; whether the scenario changed.
    pub(super) fn press_tech(
        &mut self,
        player: u32,
        press: Press,
        choice: &mut Choice,
        techs: &Techs,
    ) -> bool {
        let Some(off) = self.techs_off(player) else { return false };
        let (side, every) = match press {
            Press::Show(group) => {
                (choice.group, choice.top, choice.chosen) = (group, [0; 2], [None; 2]);
                return false;
            }
            Press::Epochs => {
                choice.epochs = !choice.epochs;
                return false;
            }
            Press::Pick(side, id) => {
                choice.chosen[side.at()] = Some(id);
                return false;
            }
            Press::Scroll(side, down) => {
                let last = techs.side(choice, side, &off).len().saturating_sub(LINES);
                let top = choice.top[side.at()].min(last);
                let moved = if down { top + LINES / 2 } else { top.saturating_sub(LINES / 2) };
                choice.top[side.at()] = moved.min(last);
                return false;
            }
            Press::Move(side) => (side, false),
            Press::MoveAll(side) => (side, true),
        };
        let lines: Vec<i32> = techs.side(choice, side, &off).iter().map(|t| t.id).collect();
        let chosen = choice.chosen[side.at()].and_then(|id| lines.iter().position(|l| *l == id));
        let (first, last) = match (every, chosen) {
            (true, _) if !lines.is_empty() => (0, lines.len() - 1),
            (false, Some(at)) => (at, at),
            _ => return false,
        };
        let changed = self.set_techs(player, &lines[first..=last], side == Side::Enabled);
        let Some(after) = self.techs_off(player) else { return changed };
        // The next line still in the list, else the one before, else the first.
        let here = |id: &&i32| after.contains(id) == (side == Side::Disabled);
        let next = lines[last..].iter().find(here);
        let next = next.or_else(|| lines[..=first].iter().rev().find(here));
        let left = techs.side(choice, side, &after).first().map(|t| t.id);
        choice.chosen[side.at()] = next.copied().or(left);
        assert!(first <= last && last < lines.len(), "lines of the list");
        changed
    }

    /// Disables or enables `ids` for `player` with what goes along, on the game's tech tree, and
    /// writes the flags into the player's record; whether one changed.
    fn set_techs(&mut self, player: u32, ids: &[i32], disabled: bool) -> bool {
        let Ok(slot) = u8::try_from(player) else { return false };
        let changes = self.with_world(|world| {
            let count = u16::try_from(world.techs().len()).unwrap_or(0);
            let before: Vec<bool> =
                (0..count).map(|at| world.tech_states(slot, at).disabled).collect();
            for id in ids {
                world.set_tech_disabled(slot, *id, disabled, true);
            }
            let now = |at: u16| (world.techs()[usize::from(at)].id, world.tech_states(slot, at));
            let after = (0..count).map(now).zip(before);
            after
                .filter(|((_, states), was)| states.disabled != *was)
                .map(|((id, states), _)| (id, states.disabled))
                .collect::<Vec<(i32, bool)>>()
        });
        let Ok(changes) = changes else { return false };
        let mut out = vec![0u8; self.players.len() + 7 * changes.len()];
        let set = scenario::players::set_techs_disabled(&self.players, player, &changes, &mut out);
        assert!(!ids.is_empty(), "techs to move");
        assert!(!self.players.is_empty(), "a players chunk");
        let Ok(Some(length)) = set else { return false };
        out.truncate(length as usize);
        self.players = out;
        !changes.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chain 1001 <- 1002 <- 2003 and 1004 apart, all units, named so that the order is by
    /// name, with the epoch's node 0.
    fn techs() -> Techs {
        let listed = [(1004, "Archer"), (2003, "Baker"), (1002, "Cook"), (1001, "Digger")];
        let listed = listed
            .map(|(id, name)| Listed { id, name: name.to_owned(), group: Group::Units })
            .to_vec();
        let tech = |id, first| game::techs::Tech {
            id,
            prerequisites: [first, 0, 0, 0],
            ..game::techs::Tech::default()
        };
        let nodes =
            vec![tech(0, 0), tech(1001, 0), tech(1002, 1001), tech(1004, 0), tech(2003, 1002)];
        Techs { listed, nodes }
    }

    /// A tech depends on itself and on what it needs through others, and on nothing else.
    #[test]
    fn a_tech_depends_on_what_it_needs() {
        let techs = techs();
        assert!(techs.depends_on(2003, 1001), "through 1002");
        assert!(techs.depends_on(1002, 1002), "itself");
        assert!(!techs.depends_on(1001, 2003), "not what needs it");
        assert!(!techs.depends_on(1004, 1001), "apart");
    }

    /// A held button moves again after 500 ms and then every 200, one a late update; a button
    /// that moves every line does not repeat.
    #[test]
    fn a_held_button_repeats() {
        let mut held = Held::start(Press::Move(Side::Enabled), 1000).unwrap();
        assert!(!held.update(1499));
        assert!(held.update(1510));
        assert!(!held.update(1709));
        assert!(held.update(2130), "three intervals, one move");
        assert!(!held.update(2309), "counted from 2110");
        assert!(held.update(2310));
        assert_eq!(Held::start(Press::MoveAll(Side::Enabled), 0), None);
    }

    /// The two lists split the radio's techs by the flag, sorted by name, or by epoch first.
    #[test]
    fn the_lists_split_by_the_flag() {
        let techs = techs();
        let mut choice = Choice::default();
        let off = BTreeSet::from([1002]);
        let ids = |choice: &Choice, side| -> Vec<i32> {
            techs.side(choice, side, &off).iter().map(|t| t.id).collect()
        };
        assert_eq!(ids(&choice, Side::Enabled), [1004, 2003, 1001], "by name");
        assert_eq!(ids(&choice, Side::Disabled), [1002]);
        choice.epochs = true;
        assert_eq!(ids(&choice, Side::Enabled), [1004, 1001, 2003], "by epoch");
        choice.group = Group::Heroes;
        assert!(ids(&choice, Side::Enabled).is_empty(), "no heroes");
    }

    /// With the user's data, a tech moved to the disabled list takes what needs it along, the
    /// flags are in the scenario's chunk and reach the game's world, and moving it all back
    /// enables every listed unit again.
    #[test]
    fn a_tech_disabled_is_saved_with_what_needs_it() {
        let Some((mut editing, copy)) = super::super::tests::waterloo("tech-page") else {
            return;
        };
        std::fs::remove_file(&copy).unwrap();
        let root = super::super::tests::root();
        let words = super::super::Words::load(&root, editing.world.colours.len());
        let techs = &words.tech_page;
        let player = editing.player_rows()[0].index;
        let before = editing.techs_off(player).expect("a tech tree");
        let pair = techs.listed.iter().find(|t| {
            !before.contains(&t.id)
                && techs.listed.iter().any(|o| {
                    o.id != t.id && !before.contains(&o.id) && techs.depends_on(o.id, t.id)
                })
        });
        let pair = pair.expect("a tech another needs");
        let (base, group) = (pair.id, pair.group);
        let mut choice = Choice { group, ..Choice::default() };
        assert!(!editing.press_tech(player, Press::Move(Side::Enabled), &mut choice, techs));
        editing.press_tech(player, Press::Pick(Side::Enabled, base), &mut choice, techs);
        assert!(editing.press_tech(player, Press::Move(Side::Enabled), &mut choice, techs));
        let off = editing.techs_off(player).expect("still a tree");
        assert!(off.contains(&base), "disabled in the chunk");
        for tech in techs.listed.iter().filter(|t| techs.depends_on(t.id, base)) {
            assert!(off.contains(&tech.id), "{} needs it", tech.name);
        }
        assert_ne!(choice.chosen[0], Some(base), "another line chosen");
        let slot = u8::try_from(player).expect("a slot");
        let world = editing
            .with_world(|world| {
                let at = world.techs().iter().position(|t| t.id == base).expect("a tech");
                world.tech_states(slot, u16::try_from(at).expect("a position")).disabled
            })
            .expect("a world");
        assert!(world, "the game reads the flag");
        editing.press_tech(player, Press::MoveAll(Side::Disabled), &mut choice, techs);
        let back = editing.techs_off(player).expect("still a tree");
        let mut shown = techs.listed.iter().filter(|t| t.group == group);
        assert!(shown.all(|t| !back.contains(&t.id)), "every tech of the radio enabled");
    }
}
