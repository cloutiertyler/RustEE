//! The setup screen's drop-downs as combo boxes (`Hud::draw_combo`, `notes/interface.md` 4):
//! the game options and each seat's player, team and citizens open their lists and a choice sets
//! the value, where the form has the combo's record and the person may change it (else the
//! lobby draws the control's label).

use super::{
    CITIZEN_COMBOS, GAME_TYPE_COMBO, KIND_COMBOS, Lobby, OPTIONS, SLOT_COUNT, TEAM_COMBOS,
};
use crate::setup::{Choice, Kind};
use view::interface::Canvas;

/// The most values a drop-down lists (the map types are the longest list).
const CHOICES_MAX: u32 = 256;
/// A slot's list (`LobbyFillPlayerTypes_005cc8a5`, kind 1; its entries' types
/// `MapLobbyPlayerTypeEntry_005c9268`): Open, Computer and Closed.
const KINDS: [Kind; 3] = [Kind::Open, Kind::Computer, Kind::Closed];

impl Lobby {
    /// Whether the drop-downs open their lists: the form knows the combos.
    fn drops(&self, hud: &crate::hud::Hud) -> bool {
        let drops = hud.combo_known(OPTIONS[0].0);
        assert!(!self.setup.settings.slots.is_empty(), "seats to list");
        drops
    }

    /// Option `choice`'s values in its list's order and the one set: the values its drop-down
    /// steps through, from the first (`FillGameSettingsComboBoxes_005ce77d`).
    pub(super) fn option_choices(&self, choice: Choice) -> (Vec<String>, u32) {
        let mut walker = self.setup.clone();
        let start = walker.settings.clone();
        let mut seen = Vec::new();
        for _ in 0..CHOICES_MAX {
            seen.push(self.option_text_of(&walker.settings, choice));
            walker.cycle(choice, true);
            if walker.settings == start {
                break;
            }
        }
        let count = u32::try_from(seen.len()).expect("bounded");
        let s = &start;
        let index = match choice {
            Choice::MapType => u32::from(s.map_type),
            Choice::MapSize => u32::from(s.map_size),
            Choice::Resources => u32::from(s.resources),
            Choice::EpochStart => u32::from(s.epoch_start),
            Choice::EpochEnd => {
                let first = if s.epoch_start >= crate::setup::EPOCHS { 0 } else { s.epoch_start };
                u32::from(s.epoch_end.saturating_sub(first))
            }
            Choice::Wonders => u32::from(s.wonders),
            Choice::Difficulty => u32::from(s.difficulty),
            Choice::Speed => u32::from(s.speed),
            Choice::Population => {
                s.population_limit.saturating_sub(self.setup.choices.population.0) / 50
            }
            Choice::Variant => {
                let at = self.setup.choices.variants.iter().position(|v| *v == s.variant);
                u32::try_from(at.unwrap_or(0)).expect("a few")
            }
        } % count.max(1);
        // The walk starts at the value set; turn it so the list starts at the first value.
        let made: Vec<String> =
            (0..count).map(|k| seen[((k + count - index) % count) as usize].clone()).collect();
        assert_eq!(made.len(), seen.len(), "every value once");
        assert!(index < count.max(1), "the value set is listed");
        (made, index)
    }

    /// The drop-downs' clicks in `events`, before the lobby's own: an option's or a team's list
    /// opens on its row, and a choice sets the value as that many steps forward. Returns
    /// whether the frame's clicks belonged to a drop-down (a list was open or opened), so the
    /// lobby's controls take none of them.
    pub fn drop_clicks(
        &mut self,
        hud: &crate::hud::Hud,
        events: &[platform::Event],
        size: (u32, u32),
    ) -> bool {
        if !self.drops(hud) {
            return false;
        }
        let open_before = self.any_open(hud);
        for (position, choice) in OPTIONS {
            if !self.changeable() {
                break;
            }
            let (values, set) = self.option_choices(choice);
            let count = u32::try_from(values.len()).expect("bounded");
            if let Some(line) = hud.combo_events(position, count, events, size) {
                for _ in 0..(line + count - set) % count.max(1) {
                    self.setup.cycle(choice, true);
                }
                self.problem = None;
            }
        }
        for slot in 0..SLOT_COUNT {
            let index = slot as usize;
            if !self.team_changeable(index) {
                continue;
            }
            let count = u32::from(crate::setup::TEAMS) + 1;
            let set = u32::from(self.setup.settings.slots[index].team);
            if let Some(line) = hud.combo_events(TEAM_COMBOS + slot, count, events, size) {
                for _ in 0..(line + count - set) % count {
                    self.setup.cycle_team(index, true);
                }
                self.problem = None;
            }
        }
        self.drop_extra_clicks(hud, events, size);
        let taken = open_before || self.any_open(hud);
        assert!(self.setup.settings.epoch_end < crate::setup::EPOCHS, "a real ending epoch");
        taken
    }

    /// The player lists' and the citizen bonus combos' choices (`lobby_messages`), where the
    /// person may change them. Alone the Game Type shows its label.
    fn drop_extra_clicks(
        &mut self,
        hud: &crate::hud::Hud,
        events: &[platform::Event],
        size: (u32, u32),
    ) {
        for slot in 0..SLOT_COUNT {
            let index = slot as usize;
            let count = u32::try_from(KINDS.len()).expect("three");
            if self.kind_changeable(index)
                && let Some(line) = hud.combo_events(KIND_COMBOS + slot, count, events, size)
            {
                self.choose_kind(index, line);
            }
            if !self.changeable() || !self.setup.settings.slots[index].kind.plays() {
                continue;
            }
            let count = u32::from(crate::setup::CITIZENS_MAX);
            if let Some(line) = hud.combo_events(CITIZEN_COMBOS + slot, count, events, size) {
                self.choose_citizens(index, i32::try_from(line).expect("an entry"));
            }
        }
    }

    /// Entry `line` of slot `slot`'s list chosen: the type it names (`EEUIELEChangePlayerType`
    /// 005ca51d; alone no person's seat lists).
    fn choose_kind(&mut self, slot: usize, line: u32) {
        assert!(slot < self.setup.settings.slots.len(), "a slot of the form");
        assert_ne!(self.setup.settings.slots[slot].kind, Kind::Human, "a person's seat is a label");
        self.problem = None;
        self.setup.set_kind(slot, KINDS[line as usize]);
    }

    /// Whether any seat plays, so its team may drop.
    fn drops_any(&self) -> bool {
        let any = self.setup.settings.slots.iter().any(|s| s.kind.plays());
        assert!(!self.setup.settings.slots.is_empty(), "seats");
        any
    }

    /// Whether any of the drop-downs' lists is open.
    fn any_open(&self, hud: &crate::hud::Hud) -> bool {
        let options = OPTIONS.iter().any(|(p, _)| hud.combo_open(*p));
        let teams = (TEAM_COMBOS..TEAM_COMBOS + SLOT_COUNT).any(|p| hud.combo_open(p));
        assert!(!teams || self.drops_any(), "a team's list opens only for a player");
        let extra = hud.combo_open(GAME_TYPE_COMBO)
            || (CITIZEN_COMBOS..CITIZEN_COMBOS + SLOT_COUNT).any(|p| hud.combo_open(p))
            || (KIND_COMBOS..KIND_COMBOS + SLOT_COUNT).any(|p| hud.combo_open(p));
        options || teams || extra
    }

    /// Every drop-down the person may open, with its values and the one set: the options, each
    /// slot's player, team and citizens, and the Game Type.
    fn drop_lists(&self) -> Vec<(u32, Vec<String>, u32)> {
        let mut lists = Vec::new();
        if self.changeable() {
            for (position, choice) in OPTIONS {
                let (values, set) = self.option_choices(choice);
                lists.push((position, values, set));
            }
        }
        let teams: Vec<String> = (0..=crate::setup::TEAMS)
            .map(|t| if t == 0 { String::new() } else { t.to_string() })
            .collect();
        let citizens: Vec<String> =
            (1..=crate::setup::CITIZENS_MAX).map(|c| c.to_string()).collect();
        let kinds = [2usize, 1, 3].map(|k| self.words.kinds[k].clone());
        for slot in 0..SLOT_COUNT {
            let index = slot as usize;
            let settings = self.setup.settings.slots[index];
            if self.kind_changeable(index) {
                let set = KINDS.iter().position(|k| *k == settings.kind).unwrap_or(0);
                let set = u32::try_from(set).expect("three");
                lists.push((KIND_COMBOS + slot, kinds.to_vec(), set));
            }
            if self.team_changeable(index) {
                lists.push((TEAM_COMBOS + slot, teams.clone(), u32::from(settings.team)));
            }
            if self.changeable() && settings.kind.plays() {
                let set = u32::from(self.setup.settings.extras.citizens[index].max(1)) - 1;
                lists.push((CITIZEN_COMBOS + slot, citizens.clone(), set));
            }
        }
        assert!(lists.iter().all(|(_, v, s)| (*s as usize) < v.len().max(1)), "a value set");
        assert!(lists.len() <= OPTIONS.len() + 3 * SLOT_COUNT as usize, "a form's lists");
        lists
    }

    /// Draws the options' and the teams' drop-downs as combo boxes, the open one last so its
    /// list lies over the rest. Returns how many it drew, 0 when the form has no combos.
    pub fn draw_drops(
        &self,
        hud: &crate::hud::Hud,
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        if !hud.combo_known(OPTIONS[0].0) {
            return 0;
        }
        let mut drawn = 0u32;
        let mut open = None;
        for (position, values, set) in self.drop_lists() {
            if hud.combo_open(position) {
                open = Some((position, values, set));
                continue;
            }
            drawn += u32::from(hud.draw_combo(position, (&values, set), size, pixels));
        }
        if let Some((position, values, set)) = open {
            drawn += u32::from(hud.draw_combo(position, (&values, set), size, pixels));
        }
        assert!(drawn <= 35, "the options and four lists a slot at most");
        drawn
    }
}

#[cfg(test)]
mod tests {
    use crate::lobby::{Lobby, SETUP_FORM};
    use crate::setup::Choice;
    use platform::{Button, Event};

    /// With the user's data, the map size's drop-down lists every size from the first with the
    /// one set selected; a click on its row opens the list, a click on its last line sets that
    /// size and closes it. The open list is captured for eyes.
    #[test]
    fn a_drop_down_opens_and_chooses() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Some(mut lobby) = Lobby::load(&root, 5) else {
            eprintln!("no game data; skipping");
            return;
        };
        let Ok(hud) = crate::hud::Hud::load(&root, SETUP_FORM) else { return };
        let (values, set) = lobby.option_choices(Choice::MapSize);
        assert_eq!(values.len(), usize::from(crate::setup::SIZES), "every size");
        assert_eq!(set, u32::from(lobby.setup.settings.map_size), "the size set selected");
        let size = (1024u32, 768u32);
        let count = u32::try_from(values.len()).unwrap();
        let (list, row) = hud.combo_list_place(2680, count, size).expect("the size's combo");
        #[allow(clippy::cast_possible_truncation, reason = "pixels")]
        let (x, y) = (((list.left + list.right) / 2.0) as i32, (list.top - 4.0) as i32);
        let up = |x, y| Event::MouseUp { button: Button::Left, x, y };
        assert!(lobby.drop_clicks(&hud, &[up(x, y)], size), "the list opened");
        assert!(hud.combo_open(2680), "open");
        let mut pixels = vec![0u32; (size.0 * size.1) as usize];
        let mut canvas = view::interface::Canvas::new(&mut pixels);
        hud.draw(size.0, size.1, false, &mut canvas);
        hud.draw_captions(size, &mut canvas);
        lobby.draw(&hud, size, &mut canvas);
        let file = root.join("game/compare/ui-screens/port-setup-size-open-1024.bmp");
        crate::hud::tests::save_bmp(&file, size, &pixels);
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "pixels")]
        let last = (list.top + 2.0 + (count as f32 - 0.5) * row) as i32;
        assert!(lobby.drop_clicks(&hud, &[up(x, last)], size), "the list took the click");
        assert!(!hud.combo_open(2680), "closed");
        assert_eq!(u32::from(lobby.setup.settings.map_size), count - 1, "the last size set");
    }
}
