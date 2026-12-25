//! The editor's selection: the units chosen on the map, in the order they were chosen
//! (`EEUIFScenarioEditor +0x21c`, a vector of units; `notes/scenario-editor.md` 3).
//!
//! The first unit is the one the units tab describes (the single-unit view, `FUN_0058be4b`);
//! the count of chosen units that carry others decides whether the cargo list shows
//! (`+0x2ac`, `EESEUnit::ShowCargo`). Clicks and lassos change it as the editor's
//! `EESEAMouseClick::Execute` (005972db) and `EESEALasso::Execute` (0059724d) do, by the kind of
//! the selection message the mouse made: the game's own selection messages
//! (`notes/network_messages.md` 3.3), read here by the editor instead of the simulation.

/// The most units the selection holds: the vector is unbounded in the original; the port's
/// bound is far above any scenario's units on one screen.
pub(super) const SELECTED_MAX: usize = 4096;

/// A click's selection message (`EESEAMouseClick`, the message's type byte at `+8`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Click {
    /// 0x48 `H`, select one unit: the selection is cleared, then the unit clicked joins it.
    Select,
    /// 0x49 `I`, add to the group: a chosen unit (or none) leaves it, another joins it.
    Toggle,
    /// 0x4b `K`, unselect all.
    Clear,
    /// 0x76 `v`, always add: an unchosen unit joins it. Which of the editor's inputs makes
    /// it is not read, so nothing in the port's editor sends it yet.
    #[cfg_attr(not(test), allow(dead_code, reason = "no input found that sends it"))]
    Add,
}

/// A lasso's selection message (`EESEALasso`, the message's type byte at `+8`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lasso {
    /// 0x4e `N`: the selection is cleared, then the lassoed units join it.
    Select,
    /// 0x4f `O`: the lassoed units not chosen join it.
    Add,
    /// 0x50 `P`: the lassoed units not chosen join it, and those chosen leave it.
    Toggle,
}

/// The chosen units by id, and how many of them carry others.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Selection {
    ids: Vec<u32>,
    carriers: u32,
}

impl Selection {
    /// The units chosen, first chosen first.
    pub(super) fn ids(&self) -> &[u32] {
        &self.ids
    }

    /// The unit the units tab describes: the first chosen.
    pub(super) fn first(&self) -> Option<u32> {
        self.ids.first().copied()
    }

    /// Whether the cargo list shows: some chosen unit carries others.
    pub(super) fn cargo_shown(&self) -> bool {
        assert!(self.carriers as usize <= self.ids.len(), "carriers are chosen units");
        self.carriers > 0
    }

    pub(super) fn contains(&self, id: u32) -> bool {
        self.ids.contains(&id)
    }

    /// `AddToSelection` (0058e1e7): the unit joins at the end, and counts toward the cargo list
    /// when it `carries` others. It does not look for the unit first; its callers do.
    pub(super) fn add(&mut self, id: u32, carries: bool) {
        assert!(!self.contains(id), "the callers add only unchosen units");
        if self.ids.len() == SELECTED_MAX {
            return;
        }
        self.ids.push(id);
        self.carriers += u32::from(carries);
        assert!(self.carriers as usize <= self.ids.len(), "carriers are chosen units");
    }

    /// `RemoveFromSelection` (0058f753): the unit leaves, if chosen, and stops counting toward
    /// the cargo list. Whether it was the first, so the units tab describes another.
    pub(super) fn remove(&mut self, id: u32, carries: bool) -> bool {
        let Some(at) = self.ids.iter().position(|chosen| *chosen == id) else { return false };
        self.ids.remove(at);
        if carries {
            self.carriers = self.carriers.saturating_sub(1);
        }
        assert!(!self.contains(id), "chosen once");
        assert!(self.carriers as usize <= self.ids.len(), "carriers are chosen units");
        at == 0
    }

    /// `RemoveFirstFromSelection` (0058f688): the first unit leaves; which it was.
    pub(super) fn remove_first(&mut self, carries: &dyn Fn(u32) -> bool) -> Option<u32> {
        let first = self.first()?;
        let was_first = self.remove(first, carries(first));
        assert!(was_first, "the first leaves");
        Some(first)
    }

    /// `ClearSelection` (0058f623): every unit leaves and the cargo list hides.
    pub(super) fn clear(&mut self) {
        self.ids.clear();
        self.carriers = 0;
        assert!(self.ids.is_empty(), "nothing chosen");
        assert!(!self.cargo_shown(), "the cargo list hides");
    }

    /// `EESEAMouseClick::Execute` (005972db): a click's message on `picked`, the unit under the
    /// mouse if any, with whether it carries others.
    pub(super) fn click(&mut self, kind: Click, picked: Option<(u32, bool)>) {
        let before = self.ids.len();
        match (kind, picked) {
            (Click::Select, _) => {
                self.clear();
                if let Some((id, carries)) = picked {
                    self.add(id, carries);
                }
            }
            (Click::Toggle, Some((id, carries))) if !self.contains(id) => self.add(id, carries),
            // A chosen unit leaves; with no unit nothing is removed.
            (Click::Toggle, Some((id, carries))) => drop(self.remove(id, carries)),
            (Click::Clear, _) => self.clear(),
            (Click::Add, Some((id, carries))) if !self.contains(id) => self.add(id, carries),
            (Click::Toggle | Click::Add, _) => {}
        }
        assert!(kind != Click::Select || self.ids.len() <= 1, "one unit at most");
        assert!(
            kind == Click::Select || kind == Click::Clear || self.ids.len().abs_diff(before) <= 1
        );
    }

    /// `EESEALasso::Execute` (0059724d) and `SelectUnits` (005971b6): a lasso's message on the
    /// units it holds, in the order found, each with whether it carries others.
    pub(super) fn lasso(&mut self, kind: Lasso, found: &[(u32, bool)]) {
        if kind == Lasso::Select {
            self.clear();
        }
        for &(id, carries) in found {
            if !self.contains(id) {
                self.add(id, carries);
            } else if kind == Lasso::Toggle {
                self.remove(id, carries);
            }
        }
        assert!(
            kind == Lasso::Toggle
                || found.iter().all(|(id, _)| self.contains(*id))
                || self.ids.len() == SELECTED_MAX
        );
        assert!(self.ids.len() <= SELECTED_MAX, "bounded");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The click messages as `EESEAMouseClick::Execute` reads them: H selects one, I toggles,
    /// v only adds, K clears; the cargo count follows the carriers in and out.
    #[test]
    fn clicks_change_the_selection_as_the_original() {
        let mut selection = Selection::default();
        selection.click(Click::Select, Some((1, true)));
        assert_eq!((selection.ids(), selection.cargo_shown()), (&[1][..], true));
        selection.click(Click::Toggle, Some((2, false)));
        selection.click(Click::Add, Some((2, false)));
        assert_eq!(selection.ids(), &[1, 2], "v does not add twice");
        selection.click(Click::Toggle, Some((1, true)));
        assert_eq!((selection.ids(), selection.cargo_shown()), (&[2][..], false));
        selection.click(Click::Toggle, None);
        assert_eq!(selection.ids(), &[2], "a toggle on nothing changes nothing");
        selection.click(Click::Select, None);
        assert!(selection.ids().is_empty(), "H on nothing clears");
        selection.click(Click::Add, Some((3, false)));
        selection.click(Click::Clear, Some((3, false)));
        assert!(selection.ids().is_empty(), "K clears");
    }

    /// The lasso messages as `SelectUnits` reads them: N replaces, O adds, P toggles; and the
    /// first unit leaving is reported so the units tab describes the next.
    #[test]
    fn lassos_and_removals_change_the_selection_as_the_original() {
        let mut selection = Selection::default();
        selection.lasso(Lasso::Add, &[(1, false), (2, true)]);
        selection.lasso(Lasso::Toggle, &[(2, true), (3, false)]);
        assert_eq!((selection.ids(), selection.cargo_shown()), (&[1, 3][..], false));
        selection.lasso(Lasso::Select, &[(4, false), (5, false)]);
        assert_eq!(selection.ids(), &[4, 5]);
        assert_eq!(selection.remove_first(&|_| false), Some(4));
        assert!(!selection.remove(9, false), "an unchosen unit");
        assert!(selection.remove(5, false), "the first left");
        assert_eq!(selection.remove_first(&|_| false), None);
    }
}
