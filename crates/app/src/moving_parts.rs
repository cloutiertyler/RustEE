//! The moving parts of the units drawn (`view::parts`), kept from tick to tick: the spinning
//! parts' and the wheels' angles are presentation, so they live here and not in the simulation.
//!
//! The original steps them in each unit's class update, seen or not. The port steps those of the
//! units it draws, by the game time since it last placed them, and forgets a unit it no longer
//! draws: one that comes out of the fog starts with its parts at rest **[port: nobody saw them
//! turn]**.

use std::collections::BTreeMap;
use view::parts::Moving;

/// One unit's parts, the model they are of (its place in `scene::Units::files`), and the game
/// time they were last shown at.
#[derive(Clone, Copy, Debug)]
struct Unit {
    model: usize,
    moving: Moving,
    seen: u32,
}

/// The parts kept, by unit, and those of the units placed, in the order placed.
#[derive(Debug, Default)]
pub struct Kept {
    units: BTreeMap<u32, Unit>,
    shown: Vec<Moving>,
    now: u32,
}

impl Kept {
    /// Starts placing the units of a world at `now` (its milliseconds, `World::now_milliseconds`);
    /// a world gone back in time, another game's, is begun afresh.
    pub fn begin(&mut self, now: u32) {
        if now < self.now {
            self.units.clear();
        }
        self.now = now;
        self.shown.clear();
        assert!(self.units.values().all(|u| u.seen <= now), "seen before now");
    }

    /// Keeps `unit`'s parts for the frame, those of its model, the `model`th, at rest as `rest`:
    /// stepped by the time since it was last shown. Returns one past their place in
    /// [`Kept::shown`], or 0 when it has none (`scene::Placed::parts`).
    pub fn of(
        &mut self,
        (model, rest): (usize, &Moving),
        world: &game::world::World<'_>,
        unit: &game::units::Unit,
    ) -> u32 {
        if rest.is_still() && world.door_open(unit) == 0.0 {
            return 0;
        }
        let now = self.now;
        let fresh = Unit { model, moving: *rest, seen: now };
        let kept = self.units.entry(unit.id).or_insert(fresh);
        if kept.model != model {
            (kept.model, kept.moving) = (model, kept.moving.changed(rest));
        }
        #[allow(clippy::cast_precision_loss, reason = "a frame's milliseconds")]
        let seconds = now.saturating_sub(kept.seen) as f32 * 0.001;
        kept.moving.follow(world, unit, seconds);
        kept.seen = now;
        self.shown.push(kept.moving);
        assert!(self.shown.len() <= world.units().len(), "once a unit");
        u32::try_from(self.shown.len()).expect("a bounded world")
    }

    /// Forgets the units not shown since [`Kept::begin`].
    pub fn end(&mut self) {
        let now = self.now;
        self.units.retain(|_, u| u.seen == now);
        assert!(self.shown.len() <= self.units.len(), "each one shown is kept");
    }

    /// The parts of the units placed, in the order placed.
    pub fn shown(&self) -> &[Moving] {
        assert!(self.shown.len() <= self.units.len(), "each one shown is kept");
        &self.shown
    }
}

#[cfg(test)]
mod tests {
    use crate::scene::Units;

    /// The user's walls, gates and citizens draw each animation with the model `dbgraphics`
    /// gives it, and the rest with their own; and a cannon's wheels and a helicopter's rotors
    /// are found.
    #[test]
    fn animations_and_parts_of_the_users_models() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db").exists() {
            return;
        }
        let objects = std::fs::read(root.join("game/data/db/dbobjects.dat")).unwrap();
        let table = db::Table::parse(&objects, db::generated::dbobjects::RECORD_BYTES).unwrap();
        let all: Vec<u16> = (0..u16::try_from(table.count()).unwrap()).collect();
        let units = Units::placing(&root, Vec::new(), vec![[1.0; 3]; 17], &all).unwrap();
        let models = crate::scene::models_of(&units);
        let sets = |class: u16, set: i32| {
            let row = db::generated::dbobjects::Row::new(table.record(u32::from(class)).unwrap());
            row.is_some_and(|r| r.unit_class() == set)
        };
        let (mut gates, mut wheels, mut spinning, mut own) = (0, 0, 0, 0);
        for (class, (model, _)) in &units.by_class {
            let looks: Vec<usize> = (0..13).map(|a| units.animated(*model, a)).collect();
            own += usize::from(looks.iter().any(|l| l != model));
            assert!(looks.iter().all(|l| *l < models.len()), "loaded models");
            if sets(*class, game::behavior::gates::GATE_CLASS) {
                let door = game::chains::gate_look(false, 1);
                gates += usize::from(units.animated(*model, door) != *model);
            }
            let parts = &units.moving[*model];
            wheels += usize::from(!parts.wheels().is_empty());
            spinning += usize::from(parts.spinners.count() > 0);
        }
        eprintln!("{own} classes with looks, {gates} gates, {wheels} wheeled, {spinning} spinning");
        assert!(own > 20 && gates > 0, "walls, gates and citizens");
        assert!(wheels > 5 && spinning > 20, "guns and aircraft");
    }
}
