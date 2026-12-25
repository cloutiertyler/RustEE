//! Tab's see-through modes in the editor. The editor's form (0058d3e1) binds Tab (scan code 0x0f,
//! no modifier asked) to the handler F5 has in a game (vtable 0082f6d8, 0064a102), which steps
//! `DAT_00919448`, and the frame draws what that mode shows through at 0.35 whichever form is
//! open (`crate::see_through`, `notes/interface.md` 9). The line the step announces (event
//! 0x418) has no chat log to take it here, so the editor says nothing **[likely]**.
//!
//! Nothing walks in the editor, so mode 1 comes to rest: a tree or a building shows through as
//! long as a unit stands behind it. The port finds those at rest, from the game's world under
//! the editor, again whenever the units drawn change.

use super::Editing;
use crate::scene::Placed;
use crate::see_through::{ModeOne, OPACITY, TreeSet, opacity};
use std::borrow::Cow;

/// A unit as the frame draws it, to tell a change: its id and its place.
type Stands = (u32, f32, f32);

/// The mode Tab has stepped to, and the units it shows through, in their ids' order, with
/// the units they were found among.
#[derive(Clone, Debug, Default)]
pub(super) struct Tabbed {
    pub(super) mode: u8,
    found: Option<(u8, Vec<Stands>)>,
    through: Vec<u32>,
}

impl Tabbed {
    /// Tab pressed: the next mode.
    pub(super) fn step(&mut self) {
        let before = self.mode;
        self.mode = crate::see_through::next(before).0;
        assert_ne!(self.mode, before, "Tab always changes the mode");
        assert!(self.mode <= 2, "one of the three modes");
    }

    /// Whether the units found are those `editing` draws, in this mode.
    fn stands(&self, editing: &Editing) -> bool {
        let Some((mode, units)) = &self.found else { return false };
        let now = editing.ids.iter().zip(&editing.placed);
        let same = *mode == self.mode
            && units.len() == editing.ids.len()
            && units.iter().zip(now).all(|(was, (id, p))| *was == (*id, p.x, p.y));
        assert!(!same || self.mode != 0, "nothing is looked for in mode 0");
        same
    }

    /// Finds again what the mode shows through, if it may have changed: `trees` are the classes
    /// it may, the owner `viewer`'s units its own. A scenario no world stands from shows none.
    pub(super) fn look(&mut self, editing: &mut Editing, (trees, viewer): (&TreeSet, u8)) {
        if self.mode == 0 {
            (self.found, self.through) = (None, Vec::new());
            return;
        }
        if self.stands(editing) {
            return;
        }
        let mode = self.mode;
        self.through = editing
            .with_world(|world| shown_through(world, mode, (trees, viewer)))
            .unwrap_or_default();
        let units = editing.ids.iter().zip(&editing.placed).map(|(id, p)| (*id, p.x, p.y));
        self.found = Some((mode, units.collect()));
        assert!(self.through.windows(2).all(|w| w[0] < w[1]), "each once, in order");
        assert!(self.stands(editing), "just found");
    }

    /// `placed`, the units with ids `ids` first, as the mode draws them: what it shows through
    /// at 0.35 and, as the game's frame does, after all that is whole (`scene::pass_of`).
    pub(super) fn dress<'a>(&self, placed: &'a [Placed], ids: &[u32]) -> Cow<'a, [Placed]> {
        assert!(ids.len() <= placed.len(), "every scenario unit is drawn");
        if self.through.is_empty() {
            return Cow::Borrowed(placed);
        }
        let mut drawn = placed.to_vec();
        for (unit, id) in drawn.iter_mut().zip(ids) {
            if self.through.binary_search(id).is_ok() {
                unit.opacity = OPACITY;
            }
        }
        drawn.sort_by_key(crate::scene::pass_of);
        assert_eq!(drawn.len(), placed.len(), "each drawn once");
        Cow::Owned(drawn)
    }
}

/// The ids of the units mode `mode` shows through in `world`, in order: in mode 2 every tree,
/// in mode 1 those a hider marks, each asked after every hider has been.
fn shown_through(
    world: &game::world::World<'_>,
    mode: u8,
    (trees, viewer): (&TreeSet, u8),
) -> Vec<u32> {
    assert!((1..=2).contains(&mode), "a mode that shows something through");
    let mut marks = ModeOne::default();
    marks.frame(world, (mode, viewer), trees);
    let clock = world.now_milliseconds();
    let units = world.units();
    if mode == 1 {
        for at in (0..units.len()).filter(|at| !trees.contains(&units[*at].class)) {
            let _ = marks.shows_through(at, clock);
        }
    }
    let mut through: Vec<u32> = units
        .iter()
        .enumerate()
        .filter(|(_, u)| trees.contains(&u.class))
        .filter(|(at, _)| {
            opacity(mode, true, mode == 1 && marks.shows_through(*at, clock)).is_some()
        })
        .map(|(_, u)| u.id)
        .collect();
    through.sort_unstable();
    through.dedup();
    assert!(through.len() <= units.len(), "units of the world");
    through
}

#[cfg(test)]
mod tests {
    use super::Tabbed;
    use crate::see_through::OPACITY;

    /// With the user's data, over a copy of Waterloo: Tab's third press comes back to the
    /// first mode; in mode 2 just the units of the classes the modes see through are drawn at
    /// 0.35, after all the whole ones; in mode 1 some of those only, none once every other unit
    /// is gone; and the units edited keep their own looks and order throughout.
    #[test]
    fn tab_shows_buildings_and_trees_through() {
        let Some((mut editing, copy)) = super::super::tests::waterloo("through") else { return };
        let table =
            std::fs::read(super::super::tests::root().join("game/data/db/dbobjects.dat")).unwrap();
        let table = db::Table::parse(&table, db::generated::dbobjects::RECORD_BYTES).unwrap();
        let trees = crate::scene::trees_of(&table);
        let before = editing.placed.clone();
        let mut tabbed = Tabbed::default();
        let faded = |tabbed: &mut Tabbed, editing: &mut super::Editing| {
            tabbed.look(editing, (&trees, 1));
            let drawn = tabbed.dress(&editing.placed, &editing.ids);
            assert_eq!(drawn.len(), editing.placed.len());
            let first = drawn.iter().position(|p| p.opacity < 1.0).unwrap_or(drawn.len());
            assert!(drawn[first..].iter().all(|p| p.opacity == OPACITY), "the faded last");
            drawn.len() - first
        };
        assert_eq!(faded(&mut tabbed, &mut editing), 0, "mode 0");
        tabbed.step();
        let behind = faded(&mut tabbed, &mut editing);
        tabbed.step();
        let all = faded(&mut tabbed, &mut editing);
        assert!(all > 100, "Waterloo's trees and farms: {all}");
        assert!(behind < all, "{behind} with a unit behind, of {all}");
        assert!(editing.placed == before, "the scenario's own units stand as they were");
        let soldiers = editing
            .with_world(|world| {
                let others = world.units().iter().filter(|u| !trees.contains(&u.class));
                others.map(|u| u.id).collect::<Vec<u32>>()
            })
            .unwrap();
        editing.delete(&soldiers);
        assert_eq!(faded(&mut tabbed, &mut editing), all, "mode 2 looks again: the same trees");
        tabbed.step();
        assert_eq!((tabbed.mode, faded(&mut tabbed, &mut editing)), (0, 0), "round again");
        tabbed.step();
        assert_eq!(faded(&mut tabbed, &mut editing), 0, "nobody stands behind anything");
        std::fs::remove_file(copy).unwrap();
    }
}
