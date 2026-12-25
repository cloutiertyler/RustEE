//! The command panel's squares as the original keeps them between rebuilds
//! (`EEUIFMGMainGroup::Update` 00651709, `notes/command_panel.md` 2): the squares are built for
//! the panel unit ([`crate::panel::entries`]) only when that unit changes or the panel is marked
//! changed, and in between each frame only refreshes their dithering and counts.
//!
//! **When it rebuilds** **[sure, read from 00651709, 0065241c, 006526b7 and the form's
//! `CopyData` 0064e197]**. The main group remembers its unit's id (`+0x14`, with `+0x20` whether
//! there is one) and the hit points it had at the rebuild (`+0x10`). Each frame the form's
//! `CopyData`, when its flag `+0x5df` is set, marks the group changed (slot 4, 006526b7: `+0x21`)
//! and clears the flag; then `Update`: with no unit before, a unit now is rebuilt for; with one
//! before, no unit now or another id rebuilds (and closes the stance and formation sub-panels);
//! the same id rebuilds only when marked changed (clearing the mark), and otherwise
//! `UpdateQueueCounts` rebuilds the squares alone when the unit's hit points are 0 where they
//! were not at the rebuild.
//!
//! **Who marks it changed.** The local player's tech tree, whenever it changes
//! (`EETechTree::RefreshInterface_005bc95a`: research, epochs, availability); the regeneration
//! and the garrison healing of a unit in the local player's selection
//! (`RegenerateHitPoints_00625b47`, `HealGarrisonedUnits_00625a31`, straight to slot 4); a
//! repaired or finished building (`EEUGBuildRepair::BuildingRepaired` 0060bd19); entering a
//! power's, heal's or garrison's targeting (`BeginCast` 0064f9c3, `BeginHeal` 0064fb30,
//! `ExecuteCommand` 00658176's Garrison) and the flare mode (00649b51), and cancelling a mode
//! (`EEUIEMGCancelUIMode` 00649862). A rebuild while a mode is on (its cancel button shown)
//! shows no squares, so a targeting mode that marks the panel empties it, and a unit chosen
//! during any mode keeps an empty panel until the mode ends.
//!
//! **[port]** The port has no callbacks from the world, so it compares between frames: the
//! person's epoch and researched techs stand for the tree's refresh, any hit point gained by a
//! selected unit of the person's for the healing and the repair, and the panel unit's
//! foundation flag for the building finished. A mode's end marks the panel changed however it
//! ends **[likely: a completed click ends the mode through the same cancel]**.

use crate::panel::{self, Aim, Entry};
use game::world::World;

/// The rebuilt squares and what decides the next rebuild.
#[derive(Debug, Default)]
pub struct Squares {
    /// The panel unit the squares were built for (`+0x14`; `None` is `+0x20` clear).
    unit: Option<u32>,
    /// Its hit points at that rebuild (`+0x10`).
    hit_points: u32,
    /// Whether it was a building site at that rebuild.
    foundation: bool,
    /// The squares.
    entries: Vec<Entry>,
    /// Marked for a rebuild (`+0x21`).
    changed: bool,
    /// The person's tech tree as last seen: epoch and researched techs, folded.
    tree: u64,
    /// The hit points of the person's selected units last frame.
    healths: Vec<(u32, u32)>,
    /// The mode last frame: a targeting aim's kind, and the flare mode.
    mode: (Option<Mode>, bool),
}

/// The kinds of aim whose start marks the panel changed, and the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// A power's, a heal's or the garrison's targeting.
    Marking,
    Other,
}

impl Squares {
    /// The panel unit the squares were last built for.
    pub fn unit(&self) -> Option<u32> {
        assert!(self.unit.is_some() || self.entries.is_empty(), "squares belong to a unit");
        assert!(self.unit.is_some() || self.hit_points == 0, "no unit, no hit points");
        self.unit
    }

    /// The squares as last built, dithered as of the last update.
    pub fn entries(&self) -> &[Entry] {
        assert!(self.entries.len() <= 96, "a square each at most");
        assert!(self.unit.is_some() || self.entries.is_empty(), "squares belong to a unit");
        &self.entries
    }

    /// One frame of `EEUIFMGMainGroup::Update` for the person `player` with the panel unit
    /// `unit` (`FUN_006518bb`) and their selection `selected`, while `moded` (an aim or the
    /// flare mode; the cancel button shown). Returns whether the squares were rebuilt.
    pub fn update(
        &mut self,
        world: &World<'_>,
        (player, unit, selected): (u8, Option<u32>, &[u32]),
        (aim, flaring): (Option<Aim>, bool),
        buttons: &panel::Buttons,
    ) -> bool {
        self.watch(world, player, selected, (aim, flaring));
        let rebuilt = match (self.unit, unit) {
            (None, None) => false,
            (None, Some(_)) => true,
            (Some(before), Some(now)) if before == now => {
                let gone = world.unit(now).map_or(0, |u| u.hit_points) == 0 && self.hit_points != 0;
                if gone && !self.changed {
                    // `UpdateQueueCounts` rebuilds the squares alone; `+0x10` stays.
                    self.entries.clear();
                }
                core::mem::take(&mut self.changed)
            }
            (Some(_), _) => true,
        };
        let moded = aim.is_some() || flaring;
        if rebuilt {
            self.rebuild(world, (player, unit), moded, buttons);
        } else if let Some(now) = self.unit {
            panel::refresh(world, now, &mut self.entries);
        }
        assert_eq!(self.unit, unit, "the squares follow the panel unit");
        assert!(!moded || !rebuilt || self.entries.is_empty(), "none while moded");
        rebuilt
    }

    /// `RebuildForUnit` (00651818) and the rebuild (00651a19): the unit, its hit points, and its
    /// squares, none while a mode is on.
    fn rebuild(
        &mut self,
        world: &World<'_>,
        (player, unit): (u8, Option<u32>),
        moded: bool,
        buttons: &panel::Buttons,
    ) {
        // A rebuild answers every mark made before it (`+0x21` is cleared as `Update` reads it).
        self.changed = false;
        let found = unit.and_then(|u| world.unit(u));
        self.unit = unit;
        self.hit_points = found.map_or(0, |u| u.hit_points);
        self.foundation = found.is_some_and(|u| u.foundation);
        self.entries = match unit {
            Some(id) if !moded => panel::entries(world, player, id, buttons),
            _ => Vec::new(),
        };
        assert!(self.entries.len() <= 96, "a square each at most");
        assert!(unit.is_some() || self.entries.is_empty(), "no unit, no squares");
    }

    /// Marks the panel changed for what the original marks it for, seen between frames.
    fn watch(
        &mut self,
        world: &World<'_>,
        player: u8,
        selected: &[u32],
        (aim, flaring): (Option<Aim>, bool),
    ) {
        let tree = tree_of(world, player);
        let healed = self.healed(world, player, selected);
        let finished =
            self.unit.and_then(|u| world.unit(u)).is_some_and(|u| self.foundation && !u.foundation);
        let mode = aim.map(|a| match a {
            Aim::Cast { .. } | Aim::Heal { .. } | Aim::Garrison { .. } => Mode::Marking,
            _ => Mode::Other,
        });
        let (before, flared) = self.mode;
        let entered = before.is_none() && mode == Some(Mode::Marking) || !flared && flaring;
        let ended = before.is_some() && mode.is_none() || flared && !flaring;
        if tree != self.tree || healed || finished || entered || ended {
            self.changed = true;
        }
        self.tree = tree;
        self.mode = (mode, flaring);
        assert!(self.healths.len() <= selected.len(), "the selection's units at most");
        assert!(!finished || self.unit.is_some(), "only a unit is finished");
    }

    /// Whether a selected unit of `player`'s gained hit points since last frame; keeps this
    /// frame's.
    fn healed(&mut self, world: &World<'_>, player: u8, selected: &[u32]) -> bool {
        let mut healed = false;
        let before = std::mem::take(&mut self.healths);
        for id in selected {
            let Some(found) = world.unit(*id).filter(|u| u.owner == player) else { continue };
            let earlier = before.iter().find(|(u, _)| u == id).map(|(_, hp)| *hp);
            healed |= earlier.is_some_and(|hp| found.hit_points > hp);
            self.healths.push((*id, found.hit_points));
        }
        assert!(self.healths.len() <= selected.len(), "a unit of the selection each");
        assert!(!healed || !before.is_empty(), "a gain needs an earlier frame");
        healed
    }
}

/// The person's tech tree folded to one number: its epoch, what counts toward the next ones and its
/// researched techs (FNV-1a).
fn tree_of(world: &World<'_>, player: u8) -> u64 {
    let Some(state) = world.player(player) else { return 0 };
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    // A building of a class built before researches nothing, but counts toward the next epoch.
    let counted = state.epoch_progress.iter().map(|c| u64::from(*c));
    let words = core::iter::once(u64::from(state.epoch)).chain(counted);
    for word in words.chain(state.researched.iter().copied()) {
        hash = (hash ^ word).wrapping_mul(0x0000_0100_0000_01b3);
    }
    assert!(state.epoch <= game::techs::EPOCH_COUNT, "an epoch of the game");
    hash
}

#[cfg(test)]
mod tests {
    use super::Squares;
    use crate::panel::{self, Aim};

    /// Waterloo's world and the command panel's buttons, or `None` without the game's data.
    fn waterloo() -> Option<(crate::sim::Sim, panel::Buttons)> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            return None;
        }
        let path = scenario.to_str().unwrap();
        let sim = crate::sim::Sim::from_path(&root, path).unwrap();
        Some((sim, panel::Buttons::load(&root).unwrap()))
    }

    /// Over Waterloo, the squares are rebuilt only as `EEUIFMGMainGroup::Update` rebuilds them:
    /// for a first unit; not again for the same one; emptied when a power's targeting marks the
    /// panel while the mode is on, and filled again when it ends; kept through a placement,
    /// which marks nothing; and empty for another unit chosen during that placement.
    #[test]
    fn the_squares_are_rebuilt_only_when_the_original_rebuilds_them() {
        let Some((mut sim, buttons)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let world = sim.world().unwrap();
        let mine = |u: &&game::units::Unit| u.alive && u.owner == 1;
        let filled: Vec<u32> = world
            .units()
            .iter()
            .filter(mine)
            .map(|u| u.id)
            .filter(|id| !panel::entries(&world, 1, *id, &buttons).is_empty())
            .take(2)
            .collect();
        let [unit, other] = filled[..] else { panic!("two of player 1's units have squares") };
        let built = panel::entries(&world, 1, unit, &buttons);
        let mut squares = Squares::default();
        let plain = (None, false);
        assert!(squares.update(&world, (1, Some(unit), &[unit]), plain, &buttons), "a first");
        assert_eq!(squares.entries(), built.as_slice());
        assert!(!squares.update(&world, (1, Some(unit), &[unit]), plain, &buttons), "the same");
        let cast = (Some(Aim::Cast { caster: unit, tech: 1, on_unit: false }), false);
        assert!(squares.update(&world, (1, Some(unit), &[unit]), cast, &buttons), "marked");
        assert!(squares.entries().is_empty(), "none while the mode is on");
        assert!(!squares.update(&world, (1, Some(unit), &[unit]), cast, &buttons));
        assert!(squares.update(&world, (1, Some(unit), &[unit]), plain, &buttons), "it ended");
        assert_eq!(squares.entries(), built.as_slice(), "filled again");
        let place = (Some(Aim::Rally { building: unit }), false);
        assert!(!squares.update(&world, (1, Some(unit), &[unit]), place, &buttons), "no mark");
        assert_eq!(squares.entries(), built.as_slice(), "kept through the placement");
        assert!(squares.update(&world, (1, Some(other), &[other]), place, &buttons), "another");
        assert!(squares.entries().is_empty(), "chosen during a mode: empty");
        assert!(squares.update(&world, (1, None, &[]), plain, &buttons), "none");
        assert_eq!(squares.unit(), None, "no panel unit");
    }

    /// The rebuild walks the class's own buildable list: every unit's tech squares come in that
    /// list's order, and an airport's third rally command (12) waits for epoch 10.
    #[test]
    fn the_rebuild_follows_the_class_list_and_the_airports_epoch() {
        let Some((mut sim, buttons)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let mut world = sim.world().unwrap();
        for unit in world.units().iter().filter(|u| u.alive && u.owner == 1) {
            let list = buttons.class_techs(unit.class);
            let at: Vec<usize> = panel::entries(&world, 1, unit.id, &buttons)
                .iter()
                .filter_map(|e| match e.what {
                    panel::What::Tech(t) => list.iter().position(|id| *id == world.techs()[t].id),
                    panel::What::Command(_) => None,
                })
                .collect();
            assert!(at.windows(2).all(|w| w[0] < w[1]), "in the class list's order: {at:?}");
        }
        let (x, y) =
            world.units().iter().find(|u| u.alive && u.owner == 1).map(|u| (u.x, u.y)).unwrap();
        let Ok(airport) = world.spawn(1, 0x42, x, y, None) else { return };
        let commands = |w: &game::world::World<'_>| -> Vec<i32> {
            panel::entries(w, 1, airport, &buttons)
                .iter()
                .filter_map(|e| match e.what {
                    panel::What::Command(c) => Some(c),
                    panel::What::Tech(_) => None,
                })
                .collect()
        };
        world.set_epoch(1, 9);
        assert!(!commands(&world).contains(&panel::AIRPORT_RALLY), "not before epoch 10");
        world.set_epoch(1, 10);
        let offered = world.kind(1, 0x42).commands.contains(&panel::AIRPORT_RALLY);
        assert_eq!(commands(&world).contains(&panel::AIRPORT_RALLY), offered, "from epoch 10");
    }
}
